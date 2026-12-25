use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumecord_manifest::{Backend, Grant, Index, Status};

use crate::XtaskError;
use crate::dist::{cross_check, load_modules, run};
use crate::new_module::unregistered;
use crate::reach::{check_reach, declared, implied, mentioned};
use crate::sunbird::{io_err, root, with_patched_at};

const HARNESS: &str = "tools/module-harness";
const BESIDE: [&str; 1] = ["message-latency"];

fn has_unsafe(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "unsafe")
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                if path.file_name().is_none_or(|name| name != "target") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[must_use]
pub fn hand_written_unsafe(dir: &Path) -> Vec<PathBuf> {
    rust_files(dir)
        .into_iter()
        .filter(|path| fs::read_to_string(path).is_ok_and(|text| has_unsafe(&text)))
        .collect()
}

const SENDS: [&str; 5] = [
    "gateway_send",
    "mark_read",
    "authorize",
    "http::",
    "discord_write::send",
];
const CALL: &str = "send(";

const fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn calls_send(source: &str) -> bool {
    source.match_indices(CALL).any(|(at, _)| {
        let starts_word = |text: &str| text.bytes().last().is_none_or(|byte| !is_ident(byte));
        let before = &source[..at];
        let defines = before
            .trim_end()
            .strip_suffix("fn")
            .is_some_and(starts_word);
        starts_word(before) && !defines
    })
}

#[must_use]
pub fn sends(source: &str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = SENDS
        .into_iter()
        .filter(|token| source.contains(token))
        .collect();
    if calls_send(source) {
        found.push(CALL);
    }
    found
}

pub fn refuse_sends(index: &Index, modules: &Path) -> Result<(), XtaskError> {
    for module in index.modules.iter().filter(|module| module.intercept_only) {
        let id = module.id.as_str();
        if let Some(grant) = [Grant::GatewaySend, Grant::Http]
            .into_iter()
            .find(|grant| module.grants.contains(grant))
        {
            return Err(XtaskError::Modules(format!(
                "module `{id}` is intercept-only and must not ask for the {} grant",
                grant.ident()
            )));
        }
        let src = modules.join(id).join("src");
        if !src.is_dir() {
            return Err(XtaskError::Modules(format!(
                "module `{id}` is intercept-only, so {} must hold its code",
                src.display()
            )));
        }
        refuse_sending(id, &src, |_| true)?;
    }
    for module in &index.modules {
        if module.toggles.iter().any(|toggle| {
            toggle.intercept_only
                && toggle.status == Status::Shipped
                && toggle.backend == Backend::Module
        }) {
            let id = module.id.as_str();
            refuse_sending(id, &modules.join(id).join("src"), |token| token != "http::")?;
        }
    }
    Ok(())
}

pub(crate) fn refuse_sending(
    id: &str,
    src: &Path,
    counts: impl Fn(&str) -> bool,
) -> Result<(), XtaskError> {
    for path in rust_files(src) {
        let text = fs::read_to_string(&path).map_err(io_err(path.display().to_string()))?;
        if let Some(token) = sends(&text).into_iter().find(|token| counts(token)) {
            return Err(XtaskError::ModuleSends {
                module: id.to_owned(),
                file: path.display().to_string(),
                token,
            });
        }
    }
    Ok(())
}

#[must_use]
pub fn crates(workspace: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(workspace)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("Cargo.toml").is_file())
        .collect();
    dirs.sort();
    dirs
}

#[must_use]
pub fn test_filters(names: &[String]) -> Vec<String> {
    names.iter().map(|name| name.replace('-', "_")).collect()
}

#[must_use]
pub fn crate_names(dirs: &[PathBuf]) -> Vec<String> {
    dirs.iter()
        .filter_map(|dir| dir.file_name()?.to_str().map(str::to_owned))
        .collect()
}

pub(crate) fn verify_reach(
    index: &Index,
    required: &[String],
    plugins: &Path,
) -> Result<(), XtaskError> {
    let checked = check_reach(&declared(index), required, plugins)?;
    println!("{checked} components reach exactly what they declare");
    Ok(())
}

pub(crate) fn pack(
    tree: &Path,
    target: &Path,
    dirs: &[PathBuf],
    out: &Path,
    dev: bool,
) -> Result<(), XtaskError> {
    if dirs.is_empty() {
        return Ok(());
    }
    let tool = target
        .join("release")
        .join(format!("plugin-pack{}", std::env::consts::EXE_SUFFIX));
    run(Command::new(tool)
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", target)
        .env_remove("RUSTUP_TOOLCHAIN")
        .args(dev.then_some("--dev"))
        .args(dirs)
        .arg("--out")
        .arg(out))
}

pub(crate) fn refuse_unsafe(dirs: &[PathBuf]) -> Result<(), XtaskError> {
    let found: Vec<String> = dirs
        .iter()
        .flat_map(|dir| hand_written_unsafe(dir))
        .map(|path| path.display().to_string())
        .collect();
    if found.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::Modules(format!(
            "modules must not contain hand-written unsafe code: {}",
            found.join(", ")
        )))
    }
}

#[must_use]
pub fn import_targets(index: &Index, plugins: &Path, modules: &Path) -> Vec<String> {
    let mut missing = Vec::new();
    for module in &index.modules {
        for toggle in module
            .toggles
            .iter()
            .filter(|toggle| toggle.status == Status::Shipped && !toggle.import.is_empty())
        {
            let rules = toggle.import.values().flat_map(BTreeMap::values);
            for (receiver, to) in rules.filter_map(|rule| {
                Some((module.receiver(toggle, Some(rule))?, rule.to.as_deref()?))
            }) {
                let (src, plugin) = match &receiver.backend {
                    Backend::SunbirdPlugin { name, .. } => (plugins.join(name).join("src"), true),
                    Backend::Module => (modules.join(module.id.as_str()).join("src"), false),
                };
                let sources: Vec<String> = rust_files(&src)
                    .iter()
                    .filter_map(|path| fs::read_to_string(path).ok())
                    .collect();
                let (key, literal) = (format!("key = \"{to}\""), format!("\"{to}\""));
                if !sources.iter().any(|source| {
                    source.contains(&key)
                        || ((!plugin || source.contains("define(")) && source.contains(&literal))
                }) {
                    missing.push(format!("{}: {to}", toggle.id));
                }
            }
        }
    }
    missing
}

pub fn missing_grants(index: &Index, modules: &Path) -> Result<Vec<String>, XtaskError> {
    let mut problems = Vec::new();
    for module in &index.modules {
        let granted = implied(module.component_grants());
        for path in rust_files(&modules.join(module.id.as_str()).join("src")) {
            let text = fs::read_to_string(&path).map_err(io_err(path.display().to_string()))?;
            problems.extend(
                mentioned(&text)
                    .into_iter()
                    .filter(|(_, grant)| !granted.contains(grant))
                    .map(|(interface, grant)| {
                        format!(
                            "{}: sunbird::plugin::{interface} needs the grant \"{}\" in module.toml",
                            path.display(),
                            grant.ident()
                        )
                    }),
            );
        }
    }
    Ok(problems)
}

pub fn check() -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let modules = root.join("modules");
    refuse_unsafe(&crates(&modules))?;
    let index = load_modules(&modules)?;
    refuse_sends(&index, &modules)?;
    let mut problems = unregistered(&root, &crate_names(&crates(&modules)))?;
    problems.extend(missing_grants(&index, &modules)?);
    if !problems.is_empty() {
        return Err(XtaskError::Modules(problems.join("\n")));
    }
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        cross_check(&index, &tree.join("plugins"))?;
        let missing = import_targets(&index, &tree.join("plugins"), &modules);
        if missing.is_empty() {
            Ok(())
        } else {
            Err(XtaskError::Build(format!(
                "import rules name settings the backing code lacks: {}",
                missing.join(", ")
            )))
        }
    })?;
    let toggles: usize = index
        .modules
        .iter()
        .map(|module| module.toggles.len())
        .sum();
    println!(
        "{} modules with {toggles} toggles check out",
        index.modules.len()
    );
    Ok(())
}

pub(crate) fn require_unix() -> Result<(), XtaskError> {
    if cfg!(windows) {
        return Err(XtaskError::Build(
            "module tests need Linux or macOS, plugin-harness loads the stand-in with dlopen"
                .to_owned(),
        ));
    }
    Ok(())
}

pub(crate) struct Prepared {
    pub stand_in: PathBuf,
}

pub(crate) fn prepare(
    tree: &Path,
    target: &Path,
    plugins: &Path,
    dirs: &[&[PathBuf]],
) -> Result<Prepared, XtaskError> {
    run(Command::new("cargo")
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", target)
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "stand-in",
            "-p",
            "plugin-pack",
        ]))?;
    if plugins.exists() {
        fs::remove_dir_all(plugins).map_err(io_err(plugins.display().to_string()))?;
    }
    for group in dirs {
        pack(tree, target, group, plugins, true)?;
    }
    Ok(Prepared {
        stand_in: target.join("release").join(format!(
            "{}stand_in{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        )),
    })
}

pub(crate) fn harness_env<'a>(
    command: &'a mut Command,
    root: &Path,
    stand_in: &Path,
    plugins: &Path,
) -> &'a mut Command {
    command
        .env("SUNBIRD_STAND_IN", stand_in)
        .env("SUNBIRD_EVENTS", root.join(HARNESS).join("events"))
        .env("SUNBIRD_PLUGINS", plugins)
}

pub fn linux_check(root: &Path, steps: Option<&str>) -> Result<(), XtaskError> {
    let mut command = Command::new("powershell");
    command
        .current_dir(root)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(root.join("tools/linux-check/run.ps1"));
    if let Some(steps) = steps {
        command.arg("-Steps").arg(steps);
    }
    run(&mut command)
}

pub fn docker_steps(names: &[String]) -> Result<String, XtaskError> {
    names
        .iter()
        .try_fold("cargo xtask module test".to_owned(), |steps, name| {
            if name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_:".contains(&byte))
            {
                Ok(format!("{steps} {name}"))
            } else {
                Err(XtaskError::Modules(format!(
                    "`{name}` names no module or scenario"
                )))
            }
        })
}

fn test_in_docker(root: &Path, names: &[String]) -> Result<(), XtaskError> {
    let steps = docker_steps(names)?;
    let running = Command::new("docker")
        .arg("info")
        .output()
        .is_ok_and(|output| output.status.success());
    if !running {
        return Err(XtaskError::Build(
            "scenarios run on Linux and macOS, and on Windows inside Docker. Start Docker Desktop and run this again, or run it in WSL. `cargo xtask module dev` tries a module in Discord without either".to_owned(),
        ));
    }
    println!("running the scenarios in Docker, the first run builds the engine and takes long");
    linux_check(root, Some(&steps))
}

pub fn test(names: &[String]) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    if cfg!(windows) {
        return test_in_docker(&root, names);
    }
    let index = load_modules(&root.join("modules"))?;
    let modules = crates(&root.join("modules"));
    let fixtures = crates(&root.join(HARNESS).join("fixtures"));
    refuse_unsafe(&modules)?;
    refuse_unsafe(&fixtures)?;
    let target = root.join("target/sunbird");
    let plugins = root.join("target/module-tests/plugins");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        let beside = BESIDE.map(|name| tree.join("plugins").join(name));
        let prepared = prepare(tree, &target, &plugins, &[&modules, &fixtures, &beside])?;
        verify_reach(&index, &crate_names(&modules), &plugins)?;
        run(harness_env(
            Command::new("cargo")
                .current_dir(&root)
                .env("CARGO_TARGET_DIR", &target),
            &root,
            &prepared.stand_in,
            &plugins,
        )
        .args(["test", "--locked", "--manifest-path"])
        .arg(root.join(HARNESS).join("Cargo.toml"))
        .arg("--")
        .args(test_filters(names)))
    })
}

pub fn reach(dir: Option<&Path>) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let index = load_modules(&root.join("modules"))?;
    let modules = crates(&root.join("modules"));
    let required = crate_names(&modules);
    if let Some(dir) = dir {
        return verify_reach(&index, &required, dir);
    }
    refuse_unsafe(&modules)?;
    let target = root.join("target/sunbird");
    let plugins = root.join("target/module-reach/plugins");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        run(Command::new("cargo")
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", &target)
            .args(["build", "--release", "--locked", "-p", "plugin-pack"]))?;
        if plugins.exists() {
            fs::remove_dir_all(&plugins).map_err(io_err(plugins.display().to_string()))?;
        }
        pack(tree, &target, &modules, &plugins, false)
    })?;
    verify_reach(&index, &required, &plugins)
}
