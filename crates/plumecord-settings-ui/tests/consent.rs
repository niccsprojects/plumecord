use std::collections::BTreeSet;

use plumecord_settings_ui::consent::{Ask, Candidate, Ledger, ask, describe};

const NAMES: [&str; 9] = [
    "gateway",
    "rewrite",
    "gateway-send",
    "discord-read",
    "discord-write",
    "http",
    "messages",
    "hooks",
    "native",
];

fn grants(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn candidate<'a>(name: &'a str, bytes: &'a [u8], names: &[&str]) -> Candidate<'a> {
    Candidate {
        name,
        bytes,
        grants: grants(names),
        origin: "https://example.com/plugin.js",
        bundled: false,
    }
}

#[test]
fn same_bytes_do_not_ask_again() {
    let mut ledger = Ledger::default();
    let plugin = candidate("fresh", b"code", &["gateway"]);
    ledger.approve(&plugin);
    assert_eq!(ask(&ledger, &plugin), Ask::Unchanged);
    assert!(ledger.allows("fresh", b"code"));
}

#[test]
fn changed_bytes_need_new_consent() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &["gateway"]));
    assert!(!ledger.allows("fresh", b"codf"));
    assert!(matches!(
        ask(&ledger, &candidate("fresh", b"codf", &["gateway"])),
        Ask::Update { .. }
    ));
}

#[test]
fn update_lists_only_added_grants() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"one", &["gateway"]));
    assert_eq!(
        ask(&ledger, &candidate("fresh", b"two", &["gateway", "http"])),
        Ask::Update {
            added: grants(&["http"]),
            kept: grants(&["gateway"]),
        }
    );
}

#[test]
fn update_with_fewer_grants_adds_nothing() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"one", &["gateway", "http"]));
    assert_eq!(
        ask(&ledger, &candidate("fresh", b"two", &["gateway"])),
        Ask::Update {
            added: BTreeSet::new(),
            kept: grants(&["gateway"]),
        }
    );
}

#[test]
fn bundled_name_asks_to_replace() {
    let mut ledger = Ledger::default();
    let mut plugin = candidate("shipped", b"mine", &["messages"]);
    plugin.bundled = true;
    let replace = Ask::ReplaceBundled {
        grants: grants(&["messages"]),
    };
    assert_eq!(ask(&ledger, &plugin), replace);

    let mut unsigned = candidate("shipped", b"mine", &["messages"]);
    ledger.approve(&unsigned);
    assert!(!ledger.replaces_bundled("shipped", b"mine"));
    unsigned.bundled = true;
    assert_eq!(ask(&ledger, &unsigned), replace);

    ledger.approve(&plugin);
    assert!(ledger.replaces_bundled("shipped", b"mine"));
    assert!(!ledger.replaces_bundled("shipped", b"other"));
    assert_eq!(ask(&ledger, &plugin), Ask::Unchanged);
}

#[test]
fn update_of_a_replacing_plugin_warns_again() {
    let mut ledger = Ledger::default();
    let mut replacing = candidate("shipped", b"mine", &["messages"]);
    replacing.bundled = true;
    ledger.approve(&replacing);
    assert_eq!(ask(&ledger, &replacing), Ask::Unchanged);

    let mut newer = candidate("shipped", b"newer", &["messages"]);
    newer.bundled = true;
    assert_eq!(
        ask(&ledger, &newer),
        Ask::ReplaceBundled {
            grants: grants(&["messages"])
        }
    );

    newer.bundled = false;
    assert!(matches!(ask(&ledger, &newer), Ask::Update { .. }));
}

#[test]
fn unknown_name_is_not_allowed() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &[]));
    assert!(!ledger.allows("other", b"code"));
    assert!(!Ledger::default().allows("fresh", b"code"));
}

#[test]
fn damaged_ledger_allows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("consents.json");
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &["gateway"]));
    ledger.save(&path).unwrap();
    let saved = std::fs::read(&path).unwrap();
    std::fs::write(&path, &saved[..saved.len() / 2]).unwrap();
    assert!(!Ledger::load(&path).allows("fresh", b"code"));
    std::fs::write(&path, b"[]").unwrap();
    assert!(!Ledger::load(&path).allows("fresh", b"code"));
    assert!(!Ledger::load(&dir.path().join("missing.json")).allows("fresh", b"code"));
}

#[test]
fn ledger_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("home").join("consents.json");
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &["gateway", "http"]));
    let mut replacing = candidate("shipped", b"mine", &[]);
    replacing.bundled = true;
    ledger.approve(&replacing);
    ledger.save(&path).unwrap();
    ledger.save(&path).unwrap();
    let loaded = Ledger::load(&path);
    assert_eq!(loaded, ledger);
    assert!(loaded.allows("fresh", b"code"));
    assert!(loaded.replaces_bundled("shipped", b"mine"));
    let left: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["consents.json"]);
}

#[test]
fn forget_removes_the_approval() {
    let mut ledger = Ledger::default();
    let plugin = candidate("fresh", b"code", &["gateway"]);
    ledger.approve(&plugin);
    ledger.forget("fresh");
    assert!(!ledger.allows("fresh", b"code"));
    assert_eq!(
        ask(&ledger, &plugin),
        Ask::Install {
            grants: grants(&["gateway"])
        }
    );
}

#[test]
fn every_permission_has_a_description() {
    let sentences: BTreeSet<&str> = NAMES.iter().map(|name| describe(name)).collect();
    assert_eq!(sentences.len(), NAMES.len());
    assert!(sentences.iter().all(|sentence| !sentence.is_empty()));
    let unknown = "Unknown permission, treat it as full access";
    assert!(!sentences.contains(unknown));
    assert_eq!(describe("teleport"), unknown);
    assert_eq!(describe(""), unknown);
}

#[test]
fn only_a_missing_file_opens_as_an_empty_ledger() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        Ledger::open(&dir.path().join("consents.json")).unwrap(),
        Ledger::default()
    );
    assert!(Ledger::open(dir.path()).is_err());
    assert_eq!(Ledger::load(dir.path()), Ledger::default());
}
