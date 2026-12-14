use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::XtaskError;
use crate::dist::{cross_check, load_modules, run};
use crate::sunbird::{io_err, root, with_patched_at};

const HARNESS: &str = "tools/module-harness";

fn has_unsafe(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "unsafe")
}

#[must_use]
pub fn hand_written_unsafe(dir: &Path) -> Vec<PathBuf> {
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
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && fs::read_to_string(&path).is_ok_and(|text| has_unsafe(&text))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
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

fn pack(tree: &Path, target: &Path, dirs: &[PathBuf], out: &Path) -> Result<(), XtaskError> {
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
        .arg("--dev")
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

pub fn check() -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let modules = root.join("modules");
    refuse_unsafe(&crates(&modules))?;
    let index = load_modules(&modules)?;
    cross_check(&index, &root.join("vendor/sunbird/plugins"))?;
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

pub fn test(names: &[String]) -> Result<(), XtaskError> {
    if cfg!(windows) {
        return Err(XtaskError::Build(
            "module tests need Linux or macOS, plugin-harness loads the stand-in with dlopen"
                .to_owned(),
        ));
    }
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let modules = crates(&root.join("modules"));
    let fixtures = crates(&root.join(HARNESS).join("fixtures"));
    refuse_unsafe(&modules)?;
    refuse_unsafe(&fixtures)?;
    let target = root.join("target/sunbird");
    let plugins = root.join("target/module-tests/plugins");
    let stand_in = target.join("release").join(format!(
        "{}stand_in{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    with_patched_at(root.join("target/sunbird-tree"), |tree| {
        run(Command::new("cargo")
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", &target)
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
            fs::remove_dir_all(&plugins).map_err(io_err(plugins.display().to_string()))?;
        }
        pack(tree, &target, &modules, &plugins)?;
        pack(tree, &target, &fixtures, &plugins)?;
        run(Command::new("cargo")
            .current_dir(&root)
            .env("CARGO_TARGET_DIR", &target)
            .env("SUNBIRD_STAND_IN", &stand_in)
            .env("SUNBIRD_EVENTS", root.join(HARNESS).join("events"))
            .env("SUNBIRD_PLUGINS", &plugins)
            .args(["test", "--locked", "--manifest-path"])
            .arg(root.join(HARNESS).join("Cargo.toml"))
            .arg("--")
            .args(test_filters(names)))
    })
}
