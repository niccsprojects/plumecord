use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumecord_update::{TrustStore, asset_name};
use serde_json::Value;

use crate::release::{build_manifest, key_changes, write_manifest};
use crate::sunbird::{io_err, root, with_patched_at};
use crate::{DistArgs, XtaskError};

pub(crate) const TARGET: &str = "x86_64-pc-windows-msvc";
const MODULES: &str = "crates/xtask/modules.json";
const BINARIES: [(&str, &str); 2] = [
    ("phoenix-inject.exe", "plumecord.exe"),
    ("phoenix.dll", "plumecord.dll"),
];

fn plugin_name(value: &Value) -> Option<String> {
    let name = value.as_str()?;
    let valid = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    valid.then(|| name.to_owned())
}

pub fn plugin_allowlist(modules_json: &Path) -> Result<BTreeSet<String>, XtaskError> {
    let bytes = fs::read(modules_json).map_err(io_err(modules_json.display().to_string()))?;
    let json: Value = serde_json::from_slice(&bytes)?;
    let invalid = |what: String| XtaskError::Modules(format!("{}: {what}", modules_json.display()));
    let modules = json["modules"]
        .as_array()
        .ok_or_else(|| invalid("modules is not a list".to_owned()))?;
    let mut names = BTreeSet::new();
    for module in modules {
        let folded = &module["sunbirdPluginsFoldedIn"];
        let Some(list) = folded.as_array() else {
            if folded.is_null() {
                continue;
            }
            return Err(invalid(format!(
                "sunbirdPluginsFoldedIn {folded} is not a list"
            )));
        };
        for value in list {
            names.insert(
                plugin_name(value)
                    .ok_or_else(|| invalid(format!("{value} is not a plugin name")))?,
            );
        }
    }
    Ok(names)
}

pub(crate) fn run(command: &mut Command) -> Result<(), XtaskError> {
    let label = format!("{command:?}");
    let status = command.status().map_err(io_err(label.clone()))?;
    if status.success() {
        Ok(())
    } else {
        Err(XtaskError::Build(format!("{label} exited with {status}")))
    }
}

fn cargo(tree: &Path, target: &Path, args: &[&str]) -> Result<(), XtaskError> {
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

fn build(tree: &Path, target: &Path, plugins: &[&String], files: &Path) -> Result<(), XtaskError> {
    cargo(
        tree,
        target,
        &[
            "--target",
            TARGET,
            "-p",
            "phoenix-inject",
            "-p",
            "phoenix-loader",
        ],
    )?;
    let built = target.join(TARGET).join("release");
    for (from, to) in BINARIES {
        copy(&built.join(from), &files.join(to))?;
    }
    if plugins.is_empty() {
        return Ok(());
    }
    cargo(tree, target, &["-p", "plugin-pack"])?;
    let pack = target
        .join("release")
        .join(format!("plugin-pack{}", std::env::consts::EXE_SUFFIX));
    run(Command::new(pack)
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", target)
        .env_remove("RUSTUP_TOOLCHAIN")
        .args(plugins.iter().map(|name| tree.join("plugins").join(name)))
        .arg("--out")
        .arg(files.join("plugins")))
}

fn reset(dir: &Path) -> Result<(), XtaskError> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            return Err(io_err(dir.display().to_string())(err));
        }
        _ => {}
    }
    fs::create_dir_all(dir).map_err(io_err(dir.display().to_string()))
}

pub fn dist(args: &DistArgs, trust: &TrustStore) -> Result<(), XtaskError> {
    if trust.keys().is_empty() {
        return Err(XtaskError::Unpinned);
    }
    let keys = key_changes(&args.add_key, &args.revoke_key)?;
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let allowed = plugin_allowlist(&root.join(MODULES))?;
    let out = std::path::absolute(args.out.clone().unwrap_or_else(|| root.join("dist")))
        .map_err(io_err("dist output directory"))?;
    let (files, release) = (out.join("files"), out.join("release"));
    reset(&files)?;
    reset(&release)?;
    let target = root.join("target/sunbird");
    let skipped = with_patched_at(root.join("target/sunbird-tree"), |tree| {
        let (present, skipped): (Vec<&String>, Vec<&String>) = allowed
            .iter()
            .partition(|name| tree.join("plugins").join(name).join("Cargo.toml").is_file());
        build(tree, &target, &present, &files)?;
        Ok(skipped.into_iter().cloned().collect::<Vec<_>>())
    })?;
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
    if !skipped.is_empty() {
        println!(
            "Skipped {} folded-in plugins that are not Sunbird plugins: {}",
            skipped.len(),
            skipped.join(", ")
        );
    }
    println!(
        "Wrote {} ({} files). Sign it offline, then upload {}",
        path.display(),
        manifest.files.len(),
        release.display()
    );
    Ok(())
}
