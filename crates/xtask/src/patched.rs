use std::process::Command;

use crate::XtaskError;
use crate::dist::{TARGET, run};
use crate::sunbird::{io_err, root, with_patched_at};

pub const PACKAGES: [&str; 5] = [
    "phoenix-inject",
    "phoenix-loader",
    "phoenix-runtime",
    "phoenix-runtime-desktop",
    "phoenix-sigs",
];
const DENY: &str = "patches/sunbird/deny.toml";

#[must_use]
pub fn test_args() -> Vec<&'static str> {
    let mut args = vec!["test", "--locked", "--target", TARGET];
    args.extend(PACKAGES.iter().flat_map(|name| ["-p", name]));
    args
}

pub fn test() -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let target = root.join("target/sunbird");
    let deny = root.join(DENY);
    with_patched_at(root.join("target/sunbird-tree"), |tree| {
        run(Command::new("cargo")
            .current_dir(tree)
            .arg("deny")
            .arg("--config")
            .arg(&deny)
            .arg("check"))?;
        run(Command::new("cargo")
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", &target)
            .args(test_args()))
    })
}
