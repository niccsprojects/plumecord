use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::XtaskError;
use crate::dist::{TARGET, cargo_binaries, load_modules, plugin_allowlist, run};
use crate::module::{harness_env, prepare, require_unix};
use crate::sunbird::{DENY, io_err, root, with_patched_at};

pub const PACKAGES: [&str; 7] = [
    "phoenix-hook",
    "phoenix-inject",
    "phoenix-loader",
    "phoenix-runtime",
    "phoenix-runtime-desktop",
    "phoenix-sigs",
    "phoenix-ui-desktop",
];
const HARNESS: &str = "tools/module-harness/Cargo.toml";
const FAST_DEPS: [&str; 2] = ["--config", "profile.dev.package.\"*\".opt-level=2"];
pub const LOCK_ARGS: [&str; 5] = [
    "metadata",
    "--locked",
    "--format-version",
    "1",
    "--manifest-path",
];

pub const CHECK_ARGS: [&str; 6] = [
    "check",
    "--locked",
    "-p",
    "plugin-harness",
    "--all-targets",
    "--quiet",
];

#[must_use]
pub fn test_args() -> Vec<&'static str> {
    let mut args = vec!["test", "--locked", "--target", TARGET];
    args.extend(PACKAGES.iter().flat_map(|name| ["-p", name]));
    args
}

pub fn test(binaries: bool) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let target = root.join("target/sunbird");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        test_in(&root, tree, &target, binaries)
    })
}

pub(crate) fn test_in(
    root: &Path,
    tree: &Path,
    target: &Path,
    binaries: bool,
) -> Result<(), XtaskError> {
    deny_in(root, tree)?;
    run(Command::new("cargo")
        .current_dir(root)
        .stdout(Stdio::null())
        .args(LOCK_ARGS)
        .arg(root.join(HARNESS)))?;
    run(Command::new("cargo")
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", target)
        .args(test_args()))?;
    run(Command::new("cargo")
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", target)
        .args(CHECK_ARGS))?;
    if binaries {
        cargo_binaries(tree, target)?;
    }
    Ok(())
}

pub(crate) fn deny_in(root: &Path, tree: &Path) -> Result<(), XtaskError> {
    run(Command::new("cargo")
        .current_dir(tree)
        .arg("deny")
        .arg("--config")
        .arg(root.join(DENY))
        .arg("check"))
}

#[must_use]
pub fn plugin_filters(names: &BTreeSet<String>) -> Vec<String> {
    names
        .iter()
        .map(|name| format!("{}::", name.replace('-', "_")))
        .collect()
}

pub fn plugins_test(names: &[String]) -> Result<(), XtaskError> {
    require_unix()?;
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let wanted: BTreeSet<String> = if names.is_empty() {
        plugin_allowlist(&load_modules(&root.join("modules"))?)
    } else {
        names.iter().cloned().collect()
    };
    let target = root.join("target/sunbird");
    let plugins = root.join("target/plugin-tests/plugins");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        let dirs: Vec<_> = wanted
            .iter()
            .map(|name| tree.join("plugins").join(name))
            .collect();
        if let Some(missing) = dirs.iter().find(|dir| !dir.is_dir()) {
            return Err(XtaskError::Build(format!(
                "no plugin at {}",
                missing.display()
            )));
        }
        let prepared = prepare(tree, &target, &plugins, &[&dirs])?;
        run(harness_env(
            Command::new("cargo")
                .current_dir(tree)
                .env("CARGO_TARGET_DIR", &target),
            &root,
            &prepared.stand_in,
            &plugins,
        )
        .arg("test")
        .args(FAST_DEPS)
        .args([
            "--locked",
            "-p",
            "plugin-harness",
            "--test",
            "plugins",
            "--",
        ])
        .args(plugin_filters(&wanted)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_follow_the_allowlist() {
        let names = BTreeSet::from(["member-count".to_owned(), "read-all".to_owned()]);
        assert_eq!(plugin_filters(&names), ["member_count::", "read_all::"]);
    }
}
