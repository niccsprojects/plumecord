use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::ValueEnum;
use plumecord_discovery::{DiscordChannel, PhoenixInstall, find_installs, installed_builds};
use plumecord_manifest::{
    Backend, Index, Module, NEWS_FILE, News, Source, Status, Upstream, build_index, parse,
};
use plumecord_update::pinned::{CI, REVOKED};
use plumecord_update::{DISCORD_BUILDS, DiscordBuilds, TrustStore, asset_name};
use semver::Version;

use crate::compat::TABLES;
use crate::discord::{NEWS, Sigscan, build_sigscan};
use crate::locators::{read_u16, read_u32};
use crate::module::{
    crate_names, crates, refuse_sending, refuse_sends, refuse_unsafe, verify_reach,
};
use crate::new_module::sunbird_plugin_grants;
use crate::notices::{THIRD_PARTY, third_party};
use crate::publish::news;
use crate::reach::implied;
use crate::release::{build_manifest, carry_keys, key_changes, write_manifest};
use crate::source::{SOURCE, source_text, write_archive};
use crate::sunbird::{git, io_err, read_pin, root, themes_crate_is_known, with_patched_at};
use crate::{DistArgs, XtaskError};

const COMMIT: &str = "commit.txt";
const SIGSCAN: &str = "sigscan.exe";
pub(crate) const TARGET: &str = "x86_64-pc-windows-msvc";
const LICENSES: [(&str, &str); 2] = [
    ("LICENSE", "LICENSE.txt"),
    ("vendor/sunbird/LICENSE", "LICENSE-Sunbird.txt"),
];
const RELEASE_PATHS: [&str; 7] = [
    "patches",
    "crates",
    "modules",
    "vendor/sunbird.pin",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
];
const REFUSED_IMPORTS: [&str; 3] = ["vcruntime", "msvcp", "msvcr"];
pub(crate) const BINARY_ARGS: [&str; 6] = [
    "--target",
    TARGET,
    "-p",
    "phoenix-inject",
    "-p",
    "phoenix-loader",
];
const PAID_TWEAKS: [&str; 2] = ["UnlockStreamQuality", "SuperReactions"];
const BINARIES: [(&str, &str); 2] = [
    ("phoenix-inject.exe", "plumecord.exe"),
    ("phoenix.dll", "plumecord.dll"),
];

fn load_module(dir: &Path) -> Result<Option<Module>, String> {
    let path = dir.join("module.toml");
    if !path.is_file() {
        return if dir.join("Cargo.toml").is_file() {
            Err(format!(
                "{} holds a crate but no module.toml",
                dir.display()
            ))
        } else {
            Ok(None)
        };
    }
    let module = fs::read_to_string(&path)
        .map_err(|err| err.to_string())
        .and_then(|text| parse(&text).map_err(|err| err.to_string()))
        .map_err(|why| format!("{}: {why}", path.display()))?;
    if dir.file_name().and_then(|name| name.to_str()) == Some(module.id.as_str()) {
        Ok(Some(module))
    } else {
        Err(format!(
            "{}: module id `{}` differs from its directory",
            path.display(),
            module.id
        ))
    }
}

pub fn load_modules(dir: &Path) -> Result<Index, XtaskError> {
    let refuse = |why: String| XtaskError::Modules(why);
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(io_err(dir.display().to_string()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    let (mut modules, mut problems) = (Vec::new(), Vec::new());
    for module_dir in &dirs {
        match load_module(module_dir) {
            Ok(module) => modules.extend(module),
            Err(why) => problems.push(why),
        }
    }
    if !problems.is_empty() {
        return Err(refuse(problems.join("\n")));
    }
    let index = build_index(modules).map_err(|err| refuse(format!("{}: {err}", dir.display())))?;
    let plugins = plugin_allowlist(&index);
    if let Some(module) = index
        .modules
        .iter()
        .find(|module| plugins.contains(module.id.as_str()))
    {
        return Err(refuse(format!(
            "module `{}` shares its name with an allow-listed Sunbird plugin",
            module.id
        )));
    }
    Ok(index)
}

#[must_use]
pub fn plugin_allowlist(index: &Index) -> BTreeSet<String> {
    index
        .modules
        .iter()
        .flat_map(|module| &module.toggles)
        .filter(|toggle| toggle.status == Status::Shipped)
        .filter_map(|toggle| match &toggle.backend {
            Backend::SunbirdPlugin { name, .. } => Some(name.clone()),
            Backend::Module => None,
        })
        .collect()
}

pub fn cross_check(index: &Index, plugins_dir: &Path) -> Result<(), XtaskError> {
    let mut problems = Vec::new();
    for toggle in index.modules.iter().flat_map(|module| &module.toggles) {
        let Backend::SunbirdPlugin { name, grants } = &toggle.backend else {
            continue;
        };
        let id = &toggle.id;
        let path = plugins_dir.join(name).join("src/lib.rs");
        let Ok(source) = fs::read_to_string(&path) else {
            if toggle.status == Status::Shipped {
                problems.push(format!(
                    "toggle {id}: Sunbird plugin `{name}` has no {}",
                    path.display()
                ));
            }
            continue;
        };
        match sunbird_plugin_grants(&source) {
            Ok(actual) if actual.is_subset(grants) && grants.is_subset(&implied(actual.clone())) => {}
            Ok(actual) => problems.push(format!(
                "toggle {id} declares grants {grants:?} but Sunbird plugin `{name}` asks for {actual:?} and what that implies"
            )),
            Err(why) => problems.push(format!("toggle {id}: {}: {why}", path.display())),
        }
        if toggle.status == Status::Shipped
            && let Err(why) = credited(toggle.upstream.as_ref(), name, &source)
        {
            problems.push(format!("toggle {id}: {why}"));
        }
        if toggle.intercept_only
            && let Err(why) = refuse_sending(name, &plugins_dir.join(name).join("src"), |_| true)
        {
            problems.push(format!("toggle {id}: {why}"));
        }
        if !toggle.paid_unlock && PAID_TWEAKS.iter().any(|tweak| source.contains(tweak)) {
            problems.push(format!(
                "toggle {id} is backed by `{name}`, which unlocks a paid feature, so it must be a paid-unlock"
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::Modules(problems.join("\n")))
    }
}

fn credited(upstream: Option<&Upstream>, name: &str, source: &str) -> Result<(), String> {
    let author = source
        .split_once("sunbird_sdk::plugin(")
        .and_then(|(_, rest)| rest.split_once("author:"))
        .and_then(|(_, rest)| rest.split('"').nth(1))
        .unwrap_or_default();
    let Some(upstream) = upstream else {
        return Err(format!("name where `{name}` comes from as its upstream"));
    };
    if ["", "Plumecord", "Sunbird"].contains(&author) || upstream.source != Source::Sunbird {
        return Ok(());
    }
    let first = author.split(',').next().unwrap_or_default().trim();
    if upstream.plugin == name && upstream.authors.iter().any(|listed| listed == first) {
        Ok(())
    } else {
        Err(format!("its upstream must be `{name}` by {author}"))
    }
}

pub(crate) fn run(command: &mut Command) -> Result<(), XtaskError> {
    let _slot = crate::cache::slot()?;
    exec(command)
}

pub(crate) fn exec(command: &mut Command) -> Result<(), XtaskError> {
    crate::cache::wrap(command);
    let label = format!("{command:?}");
    let status = command.status().map_err(io_err(label.clone()))?;
    if status.success() {
        Ok(())
    } else {
        Err(XtaskError::Build(format!("{label} exited with {status}")))
    }
}

pub(crate) fn cargo(tree: &Path, target: &Path, args: &[&str]) -> Result<(), XtaskError> {
    run(Command::new("cargo")
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", target)
        .args(["build", "--release", "--locked"])
        .args(args))
}

fn copy(from: &Path, to: &Path) -> Result<(), XtaskError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(io_err(parent.display().to_string()))?;
    }
    fs::copy(from, to)
        .map(drop)
        .map_err(io_err(format!("{} -> {}", from.display(), to.display())))
}

pub(crate) fn cargo_binaries(tree: &Path, target: &Path) -> Result<(), XtaskError> {
    let flags = format!(
        "target.{TARGET}.rustflags={}",
        serde_json::to_string(&release_flags(tree)?)?
    );
    let mut args = vec!["--config", &flags];
    args.extend(BINARY_ARGS);
    cargo(tree, target, &args)
}

pub fn release_flags(tree: &Path) -> Result<Vec<String>, XtaskError> {
    let mut flags = vec![
        "-Ctarget-feature=+crt-static".to_owned(),
        "-Clink-arg=/Brepro".to_owned(),
    ];
    flags.extend(path_flags(tree)?);
    Ok(flags)
}

fn path_flags(tree: &Path) -> Result<Vec<String>, XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let home = std::env::home_dir().unwrap_or_default();
    let cargo_home =
        std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from);
    Ok([
        (home.as_path(), "home"),
        (&cargo_home, "cargo"),
        (&root, "plumecord"),
        (tree, "sunbird"),
    ]
    .map(|(from, to)| format!("--remap-path-prefix={}={to}", from.display()))
    .into())
}

pub fn refuse_user_paths(name: &str, bytes: &[u8], home: &Path) -> Result<(), XtaskError> {
    let home = home.display().to_string();
    if home.is_empty()
        || !bytes
            .windows(home.len())
            .any(|part| part.eq_ignore_ascii_case(home.as_bytes()))
    {
        return Ok(());
    }
    Err(XtaskError::Build(format!(
        "{name} names a folder of the PC it was built on"
    )))
}

#[must_use]
pub fn imports(image: &[u8]) -> Option<Vec<String>> {
    let word = |at: usize| usize::try_from(read_u32(image, at)?).ok();
    let half = |at: usize| read_u16(image, at).map(usize::from);
    let pe = word(0x3c)?;
    if image.get(..2)? != b"MZ" || image.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let optional = pe + 24;
    if half(optional)? != 0x20b {
        return None;
    }
    let sections = optional + half(pe + 20)?;
    let count = half(pe + 6)?;
    let offset = |rva: usize| {
        (0..count).find_map(|index| {
            let section = sections + index * 40;
            let inside = rva.checked_sub(word(section + 12)?)?;
            (inside < word(section + 16)?).then_some(word(section + 20)? + inside)
        })
    };
    let mut found = Vec::new();
    for (directory, size, name) in [(1, 20, 12), (13, 32, 4)] {
        let table = word(optional + 112 + directory * 8)?;
        if table == 0 {
            continue;
        }
        let mut entry = offset(table)?;
        loop {
            let name = word(entry + name)?;
            if name == 0 {
                break;
            }
            let text = image
                .get(offset(name)?..)?
                .split(|byte| *byte == 0)
                .next()?;
            found.push(String::from_utf8_lossy(text).to_ascii_lowercase());
            entry += size;
        }
    }
    Some(found)
}

pub fn refuse_runtime_imports(name: &str, image: &[u8]) -> Result<(), XtaskError> {
    let imports = imports(image)
        .ok_or_else(|| XtaskError::Build(format!("{name} has no readable import list")))?;
    println!("{name} imports {}", imports.join(", "));
    let refused: Vec<&str> = imports
        .iter()
        .map(String::as_str)
        .filter(|import| REFUSED_IMPORTS.iter().any(|dll| import.starts_with(dll)))
        .collect();
    if refused.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::Build(format!(
            "{name} imports {}, which a clean Windows does not have. Build it with crt-static",
            refused.join(", ")
        )))
    }
}

pub fn clean_commit(root: &Path) -> Result<String, XtaskError> {
    let mut args = vec![
        "status",
        "--porcelain",
        "--no-renames",
        "--untracked-files=all",
        "--",
    ];
    args.extend(RELEASE_PATHS);
    let dirty: Vec<String> = git(root, &args)?
        .lines()
        .filter(|line| {
            Path::new(line.trim_end_matches('"'))
                .extension()
                .is_none_or(|ext| ext != "md")
        })
        .map(str::to_owned)
        .collect();
    if dirty.is_empty() {
        git(root, &["rev-parse", "HEAD"])
    } else {
        Err(XtaskError::Build(format!(
            "commit or put away these changes first, a release is built from a commit\n{}",
            dirty.join("\n")
        )))
    }
}

pub fn write_legal(
    root: &Path,
    files: &Path,
    notices: &str,
    source: &str,
) -> Result<(), XtaskError> {
    for (from, to) in LICENSES {
        copy(&root.join(from), &files.join(to))?;
    }
    for (name, text) in [(THIRD_PARTY, notices), (SOURCE, source)] {
        let path = files.join(name);
        fs::write(&path, text).map_err(io_err(path.display().to_string()))?;
    }
    Ok(())
}

fn take_binaries(
    built: &Path,
    files: &Path,
    name: fn(&(&str, &str)) -> String,
) -> Result<(), XtaskError> {
    for binary in BINARIES {
        let from = built.join(name(&binary));
        let image = fs::read(&from).map_err(io_err(from.display().to_string()))?;
        refuse_runtime_imports(binary.1, &image)?;
        copy(&from, &files.join(binary.1))?;
    }
    Ok(())
}

fn build_binaries(tree: &Path, target: &Path, files: &Path) -> Result<(), XtaskError> {
    cargo_binaries(tree, target)?;
    take_binaries(&target.join(TARGET).join("release"), files, |(from, _)| {
        (*from).to_owned()
    })
}

fn build_plugins(
    tree: &Path,
    target: &Path,
    workspaces: &[Vec<PathBuf>],
    files: &Path,
) -> Result<(), XtaskError> {
    if workspaces.iter().all(Vec::is_empty) {
        return Ok(());
    }
    cargo(tree, target, &["-p", "plugin-pack"])?;
    let pack = target
        .join("release")
        .join(format!("plugin-pack{}", std::env::consts::EXE_SUFFIX));
    let paths = path_flags(tree)?.join(" ");
    for plugins in workspaces.iter().filter(|plugins| !plugins.is_empty()) {
        run(Command::new(&pack)
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", target)
            .env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", &paths)
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(plugins)
            .arg("--out")
            .arg(files.join("plugins")))?;
    }
    Ok(())
}

pub(crate) fn reset(dir: &Path) -> Result<(), XtaskError> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            return Err(io_err(dir.display().to_string())(err));
        }
        _ => {}
    }
    fs::create_dir_all(dir).map_err(io_err(dir.display().to_string()))
}

#[must_use]
pub fn discord_builds(
    checked: impl IntoIterator<Item = (DiscordChannel, Version)>,
) -> DiscordBuilds {
    let mut builds = DiscordBuilds::default();
    for (channel, version) in checked {
        match channel {
            DiscordChannel::Stable => &mut builds.stable,
            DiscordChannel::Ptb => &mut builds.ptb,
            DiscordChannel::Canary => &mut builds.canary,
        }
        .push(version);
    }
    for list in [&mut builds.stable, &mut builds.ptb, &mut builds.canary] {
        list.sort();
        list.dedup();
    }
    builds
}

#[must_use]
pub fn supported_line(builds: &DiscordBuilds) -> String {
    let shown = |list: &[Version]| {
        let list: Vec<String> = list.iter().map(Version::to_string).collect();
        format!("[{}]", list.join(", "))
    };
    format!(
        "stable {}, ptb {}, canary {}",
        shown(&builds.stable),
        shown(&builds.ptb),
        shown(&builds.canary)
    )
}

fn accepts(launcher: &Path, exe: &Path) -> bool {
    Command::new(launcher)
        .arg("--check")
        .arg(exe)
        .status()
        .is_ok_and(|status| status.success())
}

pub(crate) fn installed() -> Vec<PhoenixInstall> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) else {
        return Vec::new();
    };
    find_installs(Path::new(&local))
        .iter()
        .flat_map(installed_builds)
        .collect()
}

fn located_builds(
    args: &DistArgs,
    files: &Path,
    parts: Option<&Path>,
) -> Result<Vec<(DiscordChannel, Version)>, XtaskError> {
    let launcher = files.join(BINARIES[0].1);
    let mut installed = installed();
    installed.retain(|build| accepts(&launcher, &build.exe));
    let mut located: Vec<&Path> = args
        .discord_exe
        .iter()
        .map(PathBuf::as_path)
        .filter(|exe| accepts(&launcher, exe))
        .collect();
    located.extend(installed.iter().map(|build| build.exe.as_path()));
    if !located.is_empty() {
        let sigscan = match parts {
            Some(parts) => Sigscan::built(&parts.join(Part::Plugins.name()).join(SIGSCAN))?,
            None => build_sigscan()?,
        };
        for exe in located {
            sigscan.ship(exe, &files.join(TABLES))?;
        }
    }
    let mut checked: Vec<_> = installed
        .into_iter()
        .map(|build| (build.channel, build.version))
        .collect();
    checked.extend(args.discord_build.iter().cloned());
    Ok(checked)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Part {
    Engine,
    Plugins,
}

impl Part {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Engine => "engine",
            Self::Plugins => "plugins",
        }
    }
}

pub fn part(which: Part, out: &Path) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let commit = clean_commit(&root)?;
    println!("Building the {} from commit {commit}", which.name());
    reset(out)?;
    let target = root.join("target/sunbird");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        if which == Part::Engine {
            themes_crate_is_known(tree)?;
            return build_binaries(tree, &target, out);
        }
        let modules = root.join("modules");
        let index = load_modules(&modules)?;
        let own = crates(&modules);
        refuse_unsafe(&own)?;
        refuse_sends(&index, &modules)?;
        let sunbird = tree.join("plugins");
        cross_check(&index, &sunbird)?;
        let bundled = plugin_allowlist(&index)
            .iter()
            .map(|name| sunbird.join(name))
            .collect();
        build_plugins(tree, &target, &[own, bundled], out)
    })?;
    if which == Part::Plugins {
        copy(build_sigscan()?.exe(), &out.join(SIGSCAN))?;
    }
    let record = out.join(COMMIT);
    fs::write(&record, &commit).map_err(io_err(record.display().to_string()))
}

pub fn take_parts(parts: &Path, commit: &str, files: &Path) -> Result<(), XtaskError> {
    for part in [Part::Engine, Part::Plugins] {
        let record = parts.join(part.name()).join(COMMIT);
        let from = fs::read_to_string(&record).map_err(io_err(record.display().to_string()))?;
        if from.trim() != commit {
            return Err(XtaskError::Build(format!(
                "the {} are from commit {}, this build is from {commit}",
                part.name(),
                from.trim()
            )));
        }
    }
    take_binaries(&parts.join(Part::Engine.name()), files, |(_, to)| {
        (*to).to_owned()
    })?;
    let plugins = parts.join(Part::Plugins.name()).join("plugins");
    let listed = fs::read_dir(&plugins).map_err(io_err(plugins.display().to_string()))?;
    for entry in listed {
        let entry = entry.map_err(io_err(plugins.display().to_string()))?;
        copy(
            &entry.path(),
            &files.join("plugins").join(entry.file_name()),
        )?;
    }
    Ok(())
}

pub fn dist(args: &DistArgs, trust: &TrustStore) -> Result<(), XtaskError> {
    dist_from(args, trust, None)
}

fn news_of(args: &DistArgs) -> Result<Option<News>, XtaskError> {
    let Some(path) = &args.notes else {
        return Ok(None);
    };
    let text = fs::read(path).map_err(io_err(path.display().to_string()))?;
    let points = news(&String::from_utf8_lossy(&text))?;
    Ok((points != [NEWS]).then(|| News {
        version: args.version.to_string(),
        points,
    }))
}

pub fn dist_from(
    args: &DistArgs,
    trust: &TrustStore,
    parts: Option<&Path>,
) -> Result<(), XtaskError> {
    if trust.keys().is_empty() {
        return Err(XtaskError::Unpinned);
    }
    let news = news_of(args)?;
    let keys = carry_keys(key_changes(&args.add_key, &args.revoke_key)?, CI, REVOKED);
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let commit = clean_commit(&root)?;
    println!("Building {} from commit {commit}", args.version);
    let modules = root.join("modules");
    let index = load_modules(&modules)?;
    let module_crates = crates(&modules);
    let own: BTreeSet<String> = crate_names(&module_crates).into_iter().collect();
    let bundled = plugin_allowlist(&index);
    let required: Vec<String> = own.union(&bundled).cloned().collect();
    refuse_unsafe(&module_crates)?;
    refuse_sends(&index, &modules)?;
    let out = std::path::absolute(args.out.clone().unwrap_or_else(|| root.join("dist")))
        .map_err(io_err("dist output directory"))?;
    let (files, release) = (out.join("files"), out.join("release"));
    let target = root.join("target/sunbird");
    let (notices, archive) = with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        themes_crate_is_known(tree)?;
        let notices = third_party(&root, tree, &bundled, &own)?;
        reset(&files)?;
        reset(&release)?;
        let sunbird = tree.join("plugins");
        cross_check(&index, &sunbird)?;
        let plugins = bundled.iter().map(|name| sunbird.join(name)).collect();
        if let Some(parts) = parts {
            take_parts(parts, &commit, &files)?;
        } else {
            build_binaries(tree, &target, &files)?;
            build_plugins(tree, &target, &[module_crates, plugins], &files)?;
        }
        let archive = write_archive(&root, tree, &commit, &args.version, &out)?;
        Ok((notices, archive))
    })?;
    verify_reach(&index, &required, &files.join("plugins"))?;
    let modules_json = files.join("modules.json");
    fs::write(&modules_json, index.to_json())
        .map_err(io_err(modules_json.display().to_string()))?;
    if let Some(news) = &news {
        let path = files.join(NEWS_FILE);
        fs::write(&path, news.json()).map_err(io_err(path.display().to_string()))?;
        let (about, others) = news.sorted(&index);
        for point in about {
            println!("News of a feature: {}", point.title);
        }
        for point in others {
            println!("News of its own: {point}");
        }
    }
    let pin = read_pin(&root.join("vendor/sunbird.pin"))?;
    let source = source_text(&args.version, &commit, &pin, &own, &bundled);
    write_legal(&root, &files, &notices, &source)?;
    let builds = discord_builds(located_builds(args, &files, parts)?);
    let builds_json = files.join(DISCORD_BUILDS);
    fs::write(&builds_json, builds.to_json()).map_err(io_err(builds_json.display().to_string()))?;
    println!("Supported Discord builds: {}", supported_line(&builds));
    let manifest = build_manifest(
        &files,
        args.channel,
        args.version.clone(),
        args.serial,
        args.downgrade_from.clone(),
        keys,
    )?;
    let home = std::env::home_dir().unwrap_or_default();
    for entry in &manifest.files {
        let installed: PathBuf = entry.path.as_str().split('/').collect();
        let built = files.join(&installed);
        let bytes = fs::read(&built).map_err(io_err(built.display().to_string()))?;
        refuse_user_paths(entry.path.as_str(), &bytes, &home)?;
        copy(
            &files.join(installed),
            &release.join(asset_name(&entry.path)),
        )?;
    }
    let path = write_manifest(&release, &manifest)?;
    if clean_commit(&root)? != commit {
        return Err(XtaskError::Build(format!(
            "the repository moved off {commit} while this was building, run dist again"
        )));
    }
    let record = out.join(COMMIT);
    let line = format!("{} serial {} {commit}\n", args.version, args.serial);
    fs::write(&record, line).map_err(io_err(record.display().to_string()))?;
    println!(
        "Wrote {} ({} files) from commit {commit}. Sign it offline, then upload {} and pass on {} with every setup",
        path.display(),
        manifest.files.len(),
        release.display(),
        archive.display()
    );
    Ok(())
}
