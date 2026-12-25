use std::collections::BTreeSet;

use plumecord_settings_ui::consent::{
    Ask, Candidate, Ledger, ask, describe, other_source, warning,
};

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
}

#[test]
fn changed_bytes_need_new_consent() {
    let mut ledger = Ledger::default();
    ledger.approve(&candidate("fresh", b"code", &["gateway"]));
    assert!(!ledger.allows("fresh", b"codf"));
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

#[test]
fn a_plugin_from_somebody_else_is_noticed() {
    let first = "https://raw.githubusercontent.com/one/plugins/v1/tidy.js";
    for same in [
        "https://raw.githubusercontent.com/one/plugins/v2/dist/tidy.js",
        "https://github.com/One/other/raw/main/tidy.js",
        "the code editor",
        "your plugins folder",
    ] {
        assert!(!other_source(first, same), "{same}");
    }
    for other in [
        "https://raw.githubusercontent.com/two/plugins/v1/tidy.js",
        "https://example.com/one/tidy.js",
        "https://github.com.example.com/one/tidy.js",
        "tidy.js",
    ] {
        assert!(other_source(first, other), "{other}");
    }
    assert!(other_source("tidy.js", first));
    assert!(!other_source("tidy.js", "tidy-2.js"));

    let mut ledger = Ledger::default();
    ledger.approve(&candidate("tidy", b"one", &[]));
    assert_eq!(ledger.origin("tidy"), Some("https://example.com/plugin.js"));
    assert_eq!(ledger.origin("other"), None);
}

#[test]
fn permissions_that_are_worse_together_say_so() {
    let says = |names: &[&str], word: &str| {
        warning(&grants(names)).is_some_and(|text| text.contains(word))
    };
    for reads in ["gateway", "rewrite", "messages", "discord-read"] {
        assert!(says(&[reads, "http"], "send your messages"), "{reads}");
        assert_eq!(warning(&grants(&[reads])), None, "{reads}");
    }
    assert!(says(&["discord-write"], "in your name"));
    assert!(says(&["hooks"], "everything") && says(&["native", "http"], "everything"));
    assert_eq!(warning(&grants(&["http"])), None);
    assert_eq!(warning(&grants(&[])), None);
}
