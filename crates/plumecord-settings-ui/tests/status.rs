use plumecord_discovery::compat::Status;
use plumecord_settings_ui::status::{STATUS_KEY, build_line, parse_status, update_line};
use serde_json::json;

fn status(update: &str, launch: &str) -> Status {
    serde_json::from_value(json!({
        "checked_at": 1,
        "update": update,
        "detail": "network unreachable",
        "discord": "2.0.101321",
        "launch": launch,
    }))
    .unwrap()
}

#[test]
fn status_key_matches_the_sdk() {
    assert_eq!(STATUS_KEY, "plumecord:status");
}

#[test]
fn parse_status_rejects_other_shapes() {
    let parsed = parse_status(r#"{"QuickReply":"Discord changed","Other":"gone"}"#);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed["QuickReply"], "Discord changed");
    assert!(parse_status("{}").is_empty());
    for other in [
        "",
        "null",
        "[]",
        r#"["a"]"#,
        r#""text""#,
        r#"{"a":1}"#,
        r#"{"a":"b","c":null}"#,
        r#"{"a":{"b":"c"}}"#,
        "{",
    ] {
        assert!(parse_status(other).is_empty(), "{other}");
    }
}

#[test]
fn update_line_for_each_outcome() {
    assert_eq!(
        update_line(&status("current", "inject"), "0.2.0"),
        "Plumecord 0.2.0 is up to date"
    );
    assert_eq!(
        update_line(&status("updated", "inject"), "0.2.0"),
        "Updated to 0.2.0"
    );
    assert_eq!(
        update_line(&status("failed", "inject"), "0.2.0"),
        "Update check failed: network unreachable"
    );
    assert_eq!(
        build_line(&status("current", "inject")),
        "Discord 2.0.101321, supported"
    );
    assert_eq!(
        build_line(&status("current", "unsupported")),
        "Discord 2.0.101321, waiting for support"
    );
    for launch in ["boot-guard", "quarantined", "asked"] {
        let line = build_line(&status("current", launch));
        assert!(line.starts_with("Discord 2.0.101321, "), "{line}");
    }
}
