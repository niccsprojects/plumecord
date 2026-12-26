use std::collections::BTreeSet;

use plumecord_settings_ui::consent::{Ask, Candidate, Ledger, ask};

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
fn changed_bytes_need_new_consent() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &["gateway"]));
    assert!(!ledger.allows("fresh", b"codf"));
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
fn unknown_name_is_not_allowed() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &[]));
    assert!(!ledger.allows("other", b"code"));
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
