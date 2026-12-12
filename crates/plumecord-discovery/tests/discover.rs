use std::fs;
use std::path::Path;

use plumecord_discovery::{DiscordChannel, find_installs};

fn build(root: &Path, channel_dir: &str, exe: &str, version: &str) {
    let dir = root.join(channel_dir).join(format!("phoenix-{version}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(exe), b"").unwrap();
}

fn settings(root: &Path, channel_dir: &str, text: &str) {
    let dir = root.join(channel_dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("launcher_settings.toml"), text).unwrap();
}

fn phoenix(root: &Path, channel_dir: &str, exe: &str, version: &str) {
    build(root, channel_dir, exe, version);
    settings(root, channel_dir, "distribution = \"phoenix\"\n");
}

fn pointer(root: &Path, channel_dir: &str, version: &str) {
    let dir = root.join(channel_dir).join("install-state");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("phoenix.toml"), format!("next = \"{version}\"\n")).unwrap();
}

#[test]
fn finds_canary_phoenix() {
    let tmp = tempfile::tempdir().unwrap();
    phoenix(
        tmp.path(),
        "DiscordCanary",
        "DiscordCanary.exe",
        "2.0.101555",
    );
    let found = find_installs(tmp.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].channel, DiscordChannel::Canary);
    assert_eq!(found[0].version.to_string(), "2.0.101555");
    let dir = tmp.path().join("DiscordCanary").join("phoenix-2.0.101555");
    assert_eq!(found[0].exe, dir.join("DiscordCanary.exe"));
    assert_eq!(found[0].dir, dir);
}

#[test]
fn ignores_electron_app_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("DiscordCanary").join("app-1.0.1424");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("DiscordCanary.exe"), b"").unwrap();
    settings(tmp.path(), "DiscordCanary", "distribution = \"phoenix\"\n");
    assert_eq!(find_installs(tmp.path()).len(), 0);
}

#[test]
fn ignores_leftover_phoenix_when_on_electron() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("Discord").join("app-1.0.9273");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("Discord.exe"), b"").unwrap();
    build(tmp.path(), "Discord", "Discord.exe", "2.0.101321");
    pointer(tmp.path(), "Discord", "2.0.101321");
    assert_eq!(find_installs(tmp.path()).len(), 0);
}

#[test]
fn ignores_non_phoenix_distribution() {
    let tmp = tempfile::tempdir().unwrap();
    build(tmp.path(), "Discord", "Discord.exe", "2.0.1");
    for text in [
        "distribution = \"electron\"\n",
        "distribution = phoenix\n",
        "other = \"phoenix\"\n",
        "",
    ] {
        settings(tmp.path(), "Discord", text);
        assert_eq!(find_installs(tmp.path()).len(), 0, "{text:?}");
    }
    settings(tmp.path(), "Discord", "  distribution=  \"phoenix\"  \r\n");
    assert_eq!(find_installs(tmp.path()).len(), 1);
}

#[test]
fn prefers_install_state_pointer() {
    let tmp = tempfile::tempdir().unwrap();
    phoenix(
        tmp.path(),
        "DiscordCanary",
        "DiscordCanary.exe",
        "2.0.101493",
    );
    phoenix(
        tmp.path(),
        "DiscordCanary",
        "DiscordCanary.exe",
        "2.0.101555",
    );
    pointer(tmp.path(), "DiscordCanary", "2.0.101493");
    let found = find_installs(tmp.path());
    assert_eq!(found[0].version.to_string(), "2.0.101493");
}

#[test]
fn falls_back_to_highest_when_pointer_is_stale_or_malformed() {
    let tmp = tempfile::tempdir().unwrap();
    phoenix(tmp.path(), "Discord", "Discord.exe", "2.0.9");
    phoenix(tmp.path(), "Discord", "Discord.exe", "2.0.10");
    pointer(tmp.path(), "Discord", "2.0.99");
    assert_eq!(find_installs(tmp.path())[0].version.to_string(), "2.0.10");
    fs::write(
        tmp.path()
            .join("Discord")
            .join("install-state")
            .join("phoenix.toml"),
        "next = oops\n",
    )
    .unwrap();
    assert_eq!(find_installs(tmp.path())[0].version.to_string(), "2.0.10");
}

#[test]
fn skips_folder_without_exe() {
    let tmp = tempfile::tempdir().unwrap();
    phoenix(tmp.path(), "DiscordPTB", "DiscordPTB.exe", "2.0.100");
    fs::create_dir_all(tmp.path().join("DiscordPTB").join("phoenix-2.0.200")).unwrap();
    pointer(tmp.path(), "DiscordPTB", "2.0.200");
    let found = find_installs(tmp.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].version.to_string(), "2.0.100");
}

#[test]
fn ignores_non_semver_suffix() {
    let tmp = tempfile::tempdir().unwrap();
    phoenix(tmp.path(), "Discord", "Discord.exe", "latest");
    assert_eq!(find_installs(tmp.path()).len(), 0);
}

#[test]
fn orders_channels() {
    let tmp = tempfile::tempdir().unwrap();
    phoenix(tmp.path(), "DiscordCanary", "DiscordCanary.exe", "2.0.3");
    phoenix(tmp.path(), "Discord", "Discord.exe", "2.0.1");
    phoenix(tmp.path(), "DiscordPTB", "DiscordPTB.exe", "2.0.2");
    let channels: Vec<_> = find_installs(tmp.path())
        .iter()
        .map(|i| i.channel)
        .collect();
    assert_eq!(
        channels,
        [
            DiscordChannel::Stable,
            DiscordChannel::Ptb,
            DiscordChannel::Canary
        ]
    );
}

#[test]
fn missing_root_is_empty() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(find_installs(&tmp.path().join("nope")).len(), 0);
}
