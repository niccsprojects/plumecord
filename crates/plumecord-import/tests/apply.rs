use std::collections::{BTreeMap, BTreeSet};

use plumecord_import::{Change, Chosen, Kind, Pending, Plan, choices};
use plumecord_manifest::{Index, ModuleId, ToggleId};
use serde_json::{Value, json};

fn toggle(id: &str, default: bool, extra: &Value) -> Value {
    let mut toggle = json!({
        "id": id,
        "title": id,
        "description": "Something long enough to explain",
        "shows": "Something visible somewhere in Discord",
        "risk": ["cosmetic"],
        "default": default,
        "status": "shipped"
    });
    for (key, value) in extra.as_object().unwrap() {
        toggle[key] = value.clone();
    }
    toggle
}

fn index() -> Index {
    let index = json!({
        "schema": 1,
        "modules": [{
            "id": "chat",
            "name": "Chat",
            "summary": "Chat helpers",
            "tier": "P1",
            "version": "0.1.0",
            "authors": [],
            "toggle": [
                toggle("Alpha", false, &json!({})),
                toggle("Beta", true, &json!({})),
                toggle("Extra", false, &json!({})),
                toggle("ClearUrls", false, &json!({
                    "backend": { "sunbird-plugin": { "name": "clear-urls" } }
                })),
                toggle("PaidThemes", false, &json!({
                    "risk": ["account-risk"],
                    "paid-unlock": true,
                    "backend": { "sunbird-plugin": { "name": "paid-themes" } }
                }))
            ]
        }]
    });
    Index::from_json(&serde_json::to_vec(&index).unwrap()).unwrap()
}

fn change(toggle: &str, on: bool) -> Change {
    Change {
        module: ModuleId("chat".to_owned()),
        toggle: ToggleId(toggle.to_owned()),
        title: toggle.to_owned(),
        on,
    }
}

fn plan(changes: Vec<Change>, confirm: Vec<Change>) -> Plan {
    Plan {
        source: Kind::Vencord,
        changes,
        confirm,
        settings: BTreeMap::new(),
        pending: Pending::default(),
        report: Vec::new(),
    }
}

fn apply(current: &Value, plan: &Plan, confirmed: &[&str]) -> Value {
    let confirmed: BTreeSet<ToggleId> = confirmed
        .iter()
        .map(|id| ToggleId((*id).to_owned()))
        .collect();
    let bytes = choices(current.to_string().as_bytes(), plan, &confirmed, &index());
    serde_json::from_slice(&bytes).unwrap()
}

fn listed(file: &Value, list: &str, name: &str) -> bool {
    file[list]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item == name)
}

#[test]
fn unconfirmed_account_risk_stays_off() {
    let current = json!({ "enabled": ["paid-themes"] });
    let file = apply(
        &current,
        &plan(
            vec![change("ClearUrls", true)],
            vec![change("PaidThemes", true)],
        ),
        &[],
    );
    assert!(listed(&file, "disabled", "paid-themes"));
    assert!(!listed(&file, "enabled", "paid-themes"));
    assert!(listed(&file, "enabled", "clear-urls"));
}

#[test]
fn settings_overwrite_only_the_imported_keys() {
    let current = json!({
        "enabled": ["chat", "clear-urls"],
        "settings": {
            "clear-urls": { "keep": "old", "stale": 1 },
            "chat": { "Alpha": true, "size": 3, "old": "x" },
            "other": { "a": 1 }
        }
    });
    let mut plan = plan(vec![], vec![]);
    plan.settings = BTreeMap::from([
        (
            "clear-urls".to_owned(),
            BTreeMap::from([("keep".to_owned(), Chosen::Text("new".to_owned()))]),
        ),
        (
            "chat".to_owned(),
            BTreeMap::from([
                ("size".to_owned(), Chosen::Number(5.0)),
                ("words".to_owned(), Chosen::List(vec!["a".to_owned()])),
            ]),
        ),
    ]);
    let file = apply(&current, &plan, &[]);
    assert_eq!(
        file["settings"]["clear-urls"],
        json!({ "keep": "new", "stale": 1 })
    );
    assert_eq!(
        file["settings"]["chat"],
        json!({ "Alpha": true, "size": 5.0, "old": "x", "words": ["a"] })
    );
    assert_eq!(file["settings"]["other"], json!({ "a": 1 }));
    assert_eq!(file["enabled"], json!(["chat", "clear-urls"]));
}

#[test]
fn outside_plugins_are_untouched() {
    let current = json!({
        "enabled": ["my-plugin"],
        "disabled": ["third-party"],
        "settings": {
            "my-plugin": { "list": [1, 2], "deep": { "x": null } },
            "third-party": { "on": true }
        }
    });
    let file = apply(
        &current,
        &plan(
            vec![change("Alpha", true), change("ClearUrls", false)],
            vec![],
        ),
        &[],
    );
    assert!(listed(&file, "enabled", "my-plugin"));
    assert!(listed(&file, "disabled", "third-party"));
    assert_eq!(
        file["settings"]["my-plugin"],
        current["settings"]["my-plugin"]
    );
    assert_eq!(
        file["settings"]["third-party"],
        current["settings"]["third-party"]
    );
}
