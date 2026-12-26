use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plumecord_import::{
    BACKUPS, Kind, Pending, Plugin, STATE_FILE, State, restore, snapshot, write_atomic,
};
use serde_json::{Value, json};

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
}

fn put(home: &Path, name: &str, bytes: &[u8]) {
    fs::write(home.join(name), bytes).unwrap();
}

fn get(home: &Path, name: &str) -> Option<Vec<u8>> {
    fs::read(home.join(name)).ok()
}

fn backups(home: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(home.join(BACKUPS))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn plugin(on: bool, settings: &Value) -> Plugin {
    Plugin {
        on,
        settings: settings.as_object().unwrap().clone().into_iter().collect(),
    }
}

fn pending(plugins: &[(&str, Plugin)]) -> State {
    State {
        prompted: true,
        pending: Pending {
            source: Some(Kind::Vencord),
            plugins: plugins
                .iter()
                .map(|(name, plugin)| ((*name).to_owned(), plugin.clone()))
                .collect(),
        },
        arrival: None,
    }
}

#[test]
fn snapshot_then_restore_gives_back_the_same_bytes() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let plugins = b"{\n  \"enabled\": [\"chat\"],\n  \"debug_shell\": true\n}";
    put(home, "plugins.json", plugins);
    pending(&[("Later", plugin(true, &json!({ "a": 1 })))])
        .save(home)
        .unwrap();
    let state = get(home, STATE_FILE).unwrap();

    snapshot(home, at(0)).unwrap();
    write_atomic(&home.join("plugins.json"), b"{\"enabled\": []}").unwrap();
    State::default().save(home).unwrap();
    restore(home).unwrap();

    assert_eq!(get(home, "plugins.json").unwrap(), plugins);
    assert_eq!(get(home, STATE_FILE).unwrap(), state);
    let mut left: Vec<String> = fs::read_dir(home)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [BACKUPS, STATE_FILE, "plugins.json"]);
    assert!(backups(home).iter().all(|name| !name.starts_with('.')));
}

#[test]
fn restore_leaves_update_settings_alone() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    put(home, "plugins.json", b"{}");
    put(home, "launcher.conf", b"auto_update=1\n");
    let backup = snapshot(home, at(0)).unwrap();
    assert!(!backup.join("launcher.conf").exists());
    put(home, "launcher.conf", b"auto_update=0\n");
    restore(home).unwrap();
    assert_eq!(get(home, "launcher.conf").unwrap(), b"auto_update=0\n");

    fs::remove_file(home.join("launcher.conf")).unwrap();
    snapshot(home, at(1)).unwrap();
    put(home, "launcher.conf", b"auto_update=1\n");
    restore(home).unwrap();
    assert_eq!(get(home, "launcher.conf").unwrap(), b"auto_update=1\n");
}

#[test]
fn restore_removes_files_that_did_not_exist() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    snapshot(home, at(0)).unwrap();
    put(home, "plugins.json", b"{\"enabled\": [\"x\"]}");
    restore(home).unwrap();
    assert!(get(home, "plugins.json").is_none());
    fs::create_dir(home.join("plugins.json")).unwrap();
    fs::write(home.join("plugins.json").join("kept"), b"").unwrap();
    assert!(restore(home).is_err());
}

#[test]
fn failed_write_leaves_the_old_state() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let target = home.join("plugins.json");
    fs::create_dir(&target).unwrap();
    put(&target, "inside", b"old");
    assert!(write_atomic(&target, b"new").is_err());
    assert_eq!(get(&target, "inside").unwrap(), b"old");
    assert_eq!(fs::read_dir(home).unwrap().count(), 1);
}
