use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumecord_discovery::{DiscordChannel, find_installs, installed_builds};
use plumecord_manifest::{Backend, Index, Status, build_index, parse};
use plumecord_update::{DISCORD_BUILDS, DiscordBuilds, TrustStore, asset_name};
use semver::Version;

use crate::module::{crate_names, crates, refuse_sends, refuse_unsafe, verify_reach};
use crate::new_module::sunbird_plugin_grants;
use crate::reach::implied;
use crate::release::{build_manifest, key_changes, write_manifest};
use crate::sunbird::{io_err, root, themes_crate_is_known, with_patched_at};
use crate::{DistArgs, XtaskError};

pub(crate) const TARGET: &str = "x86_64-pc-windows-msvc";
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

pub fn load_modules(dir: &Path) -> Result<Index, XtaskError> {
    let refuse = |why: String| XtaskError::Modules(why);
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(io_err(dir.display().to_string()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    let mut modules = Vec::new();
    for module_dir in &dirs {
        let path = module_dir.join("module.toml");
        if !path.is_file() {
            if module_dir.join("Cargo.toml").is_file() {
                return Err(refuse(format!(
                    "{} holds a crate but no module.toml",
                    module_dir.display()
                )));
            }
            continue;
        }
        let text = fs::read_to_string(&path).map_err(io_err(path.display().to_string()))?;
        let module = parse(&text).map_err(|err| refuse(format!("{}: {err}", path.display())))?;
        if module_dir.file_name().and_then(|name| name.to_str()) != Some(module.id.as_str()) {
            return Err(refuse(format!(
                "{}: module id `{}` differs from its directory",
                path.display(),
                module.id
            )));
        }
        modules.push(module);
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

fn build(
    tree: &Path,
    target: &Path,
    workspaces: &[Vec<PathBuf>],
    files: &Path,
) -> Result<(), XtaskError> {
    cargo(tree, target, &BINARY_ARGS)?;
    let built = target.join(TARGET).join("release");
    for (from, to) in BINARIES {
        copy(&built.join(from), &files.join(to))?;
    }
    if workspaces.iter().all(Vec::is_empty) {
        return Ok(());
    }
    cargo(tree, target, &["-p", "plugin-pack"])?;
    let pack = target
        .join("release")
        .join(format!("plugin-pack{}", std::env::consts::EXE_SUFFIX));
    for plugins in workspaces.iter().filter(|plugins| !plugins.is_empty()) {
        run(Command::new(&pack)
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", target)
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

fn installed_and_accepted(launcher: &Path) -> Vec<(DiscordChannel, Version)> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) else {
        return Vec::new();
    };
    find_installs(Path::new(&local))
        .iter()
        .flat_map(installed_builds)
        .filter(|build| {
            Command::new(launcher)
                .arg("--check")
                .arg(&build.exe)
                .status()
                .is_ok_and(|status| status.success())
        })
        .map(|build| (build.channel, build.version))
        .collect()
}

pub fn dist(args: &DistArgs, trust: &TrustStore) -> Result<(), XtaskError> {
    if trust.keys().is_empty() {
        return Err(XtaskError::Unpinned);
    }
    let keys = key_changes(&args.add_key, &args.revoke_key)?;
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let modules = root.join("modules");
    let index = load_modules(&modules)?;
    let module_crates = crates(&modules);
    let mut required = crate_names(&module_crates);
    required.extend(plugin_allowlist(&index));
    refuse_unsafe(&module_crates)?;
    refuse_sends(&index, &modules)?;
    let out = std::path::absolute(args.out.clone().unwrap_or_else(|| root.join("dist")))
        .map_err(io_err("dist output directory"))?;
    let (files, release) = (out.join("files"), out.join("release"));
    let target = root.join("target/sunbird");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        themes_crate_is_known(tree)?;
        reset(&files)?;
        reset(&release)?;
        let sunbird = tree.join("plugins");
        cross_check(&index, &sunbird)?;
        let plugins = plugin_allowlist(&index)
            .iter()
            .map(|name| sunbird.join(name))
            .collect();
        build(tree, &target, &[module_crates, plugins], &files)
    })?;
    verify_reach(&index, &required, &files.join("plugins"))?;
    let modules_json = files.join("modules.json");
    fs::write(&modules_json, index.to_json())
        .map_err(io_err(modules_json.display().to_string()))?;
    let mut checked = installed_and_accepted(&files.join(BINARIES[0].1));
    checked.extend(args.discord_build.iter().cloned());
    let builds = discord_builds(checked);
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
    for entry in &manifest.files {
        let installed: PathBuf = entry.path.as_str().split('/').collect();
        copy(
            &files.join(installed),
            &release.join(asset_name(&entry.path)),
        )?;
    }
    let path = write_manifest(&release, &manifest)?;
    println!(
        "Wrote {} ({} files). Sign it offline, then upload {}",
        path.display(),
        manifest.files.len(),
        release.display()
    );
    Ok(())
}
