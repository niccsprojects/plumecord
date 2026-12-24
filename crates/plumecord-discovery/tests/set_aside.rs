use std::fs;
use std::path::{Path, PathBuf};

use plumecord_discovery::set_aside_dirs;

fn made(root: &Path, dirs: &[&str]) -> Vec<PathBuf> {
    dirs.iter()
        .map(|dir| {
            let dir = root.join(dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        })
        .collect()
}

fn found(root: &Path) -> Vec<PathBuf> {
    let mut dirs = set_aside_dirs(root, "plumecord");
    dirs.sort();
    dirs
}

#[cfg(windows)]
fn link(from: &Path, to: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([from, to])
        .output()
        .unwrap();
    assert!(made.status.success());
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) {
    std::os::unix::fs::symlink(to, from).unwrap();
}

#[test]
fn only_our_folders_in_what_discord_set_aside() {
    let tmp = tempfile::tempdir().unwrap();
    let ours = made(
        tmp.path(),
        &[
            "Discord-PhoenixData.unmerged/plumecord",
            "Discord-PhoenixData.unmerged-2/plumecord",
            "Discord-PhoenixData.unmerged-2/plumecord.restored",
            "DiscordCanary/phoenix.unmerged-12/plumecord",
        ],
    );
    made(
        tmp.path(),
        &[
            "Discord-PhoenixData/plumecord",
            "Discord-PhoenixData.unmerged-2/store",
            "Discord-PhoenixData.unmerged-2/plumecord-other",
            "Discord-PhoenixData.unmerged-old/plumecord",
            "Discord-PhoenixData.unmerged-/plumecord",
            "Discord-PhoenixData.backup/plumecord",
            "Other-PhoenixData.unmerged-2/plumecord",
        ],
    );
    fs::create_dir_all(tmp.path().join("DiscordPTB-PhoenixData.unmerged-2")).unwrap();
    fs::write(
        tmp.path()
            .join("DiscordPTB-PhoenixData.unmerged-2/plumecord"),
        "a file",
    )
    .unwrap();
    assert_eq!(found(tmp.path()), ours);
}

#[test]
fn a_link_is_never_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    made(elsewhere.path(), &["plumecord"]);
    made(tmp.path(), &["Discord-PhoenixData.unmerged-2"]);
    link(
        &tmp.path()
            .join("Discord-PhoenixData.unmerged-2/plumecord")
            .components()
            .collect::<PathBuf>(),
        &elsewhere.path().join("plumecord"),
    );
    link(
        &tmp.path().join("Discord-PhoenixData.unmerged-3"),
        elsewhere.path(),
    );
    assert_eq!(found(tmp.path()), Vec::<PathBuf>::new());
}
