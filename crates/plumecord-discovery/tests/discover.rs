use std::fs;
use std::path::Path;

use plumecord_discovery::{base, data_dir, find_installs, install_of};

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
fn a_new_app_elsewhere_is_not_hidden_by_an_old_one_left_in_appdata() {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path().join("Local");
    let shared = tmp.path().join("ProgramData").join("name");
    let places = [local.clone(), shared.clone()];
    fs::create_dir_all(local.join("Discord").join("app-1.0.9244")).unwrap();
    fs::write(local.join("Discord").join("Update.exe"), "").unwrap();
    assert_eq!(base(&places, None, &[]), local);

    build(&shared, "Discord", "Discord.exe", "2.0.102170");
    pointer(&shared, "Discord", "2.0.102170");
    let settings_text = "phoenix_retry = \"requested\"\ndistribution = \"phoenix\"\n";
    settings(&shared, "Discord", settings_text);
    assert_eq!(base(&places, None, &[]), shared);
    let there = find_installs(&shared).remove(0);
    assert_eq!(install_of(&there.exe).as_ref(), Some(&there));
    assert_eq!(
        data_dir(&shared.join("Discord")),
        shared.join("Discord").join("phoenix")
    );

    phoenix(&local, "Discord", "Discord.exe", "2.0.102201");
    assert_eq!(base(&places, None, &[]), local, "the newer one");
    let running = std::slice::from_ref(&there);
    assert_eq!(base(&places, None, running), shared, "the open one");
    assert_eq!(base(&places[..1], None, running), shared);
    let chosen = local.join("Discord");
    assert_eq!(base(&places, Some(&chosen), running), local, "a choice");

    settings(&shared, "Discord", "distribution = \"app\"\n");
    settings(&local, "Discord", "distribution = \"app\"\n");
    assert!(places.iter().all(|place| find_installs(place).is_empty()));
    fs::remove_file(shared.join("Discord").join("launcher_settings.toml")).unwrap();
    assert!(
        find_installs(&shared).is_empty(),
        "Discord opens the old app"
    );
    let log = r"selected C:\ProgramData\name\Discord\phoenix-2.0.102170 from install-state: no legacy pointer";
    fs::write(shared.join("Discord").join("updater_launcher.log"), log).unwrap();
    assert_eq!(base(&places, None, &[]), shared, "it opened the new one");
}
