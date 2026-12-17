use plumecord_discovery::compat::{
    Status, UPDATE_CHECK_FAILED, UPDATE_NOT_INSTALLED, UPDATE_ROLLED_BACK,
};
use plumecord_discovery::hold::{HoldState, MAX_HOLD, Verdict};
use plumecord_settings_ui::status::{STATUS_KEY, build_line, hold_line, parse_status, update_line};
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
        "Update failed"
    );
    assert_eq!(
        update_line(&status("off", "inject"), "0.2.0"),
        "Plumecord 0.2.0, updates are off"
    );
    assert_eq!(
        update_line(&status("unpinned", "inject"), "0.2.0"),
        "Plumecord 0.2.0, this build does not check for updates"
    );
    assert_eq!(
        update_line(&status("unchecked", "inject"), "0.2.0"),
        "Plumecord 0.2.0, updates were not checked on this start"
    );
    for outcome in [
        "current",
        "updated",
        "failed",
        "off",
        "unpinned",
        "unchecked",
    ] {
        let line = update_line(&status(outcome, "inject"), "0.2.0");
        assert!(!line.contains(['\n', ':', '\u{2014}']), "{line}");
        if outcome != "current" {
            assert!(!line.contains("up to date"), "{line}");
        }
    }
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

#[test]
fn failed_update_shows_no_raw_error() {
    let mut failed = status("failed", "inject");
    for cause in [
        UPDATE_CHECK_FAILED,
        UPDATE_ROLLED_BACK,
        UPDATE_NOT_INSTALLED,
    ] {
        cause.clone_into(&mut failed.detail);
        assert_eq!(
            update_line(&failed, "0.2.0"),
            format!("Update failed. {cause}")
        );
    }
    assert_eq!(UPDATE_ROLLED_BACK, "The update was rolled back");
    for raw in [
        "",
        "network unreachable",
        "Could not reach the update server.\n\nDetails: dns",
        "The update was rolled back: os error 5 at C:\\Users\\someone",
        " The update was rolled back",
    ] {
        raw.clone_into(&mut failed.detail);
        assert_eq!(update_line(&failed, "0.2.0"), "Update failed", "{raw}");
    }
}

#[test]
fn pending_restart_wins_the_update_line() {
    let mut pending = status("updated", "inject");
    assert_eq!(
        update_line(&pending, "0.1.0-alpha.19"),
        "Updated to 0.1.0-alpha.19"
    );
    pending.restart_pending = true;
    for outcome in [
        "current",
        "updated",
        "failed",
        "off",
        "unpinned",
        "unchecked",
    ] {
        pending.update = status(outcome, "inject").update;
        assert_eq!(
            update_line(&pending, "0.1.0-alpha.19"),
            "Restart Discord to finish the update to 0.1.0-alpha.19"
        );
    }
}

fn held(verdict: &str, held: bool, latest: Option<&str>) -> HoldState {
    serde_json::from_value(json!({
        "channel": "stable",
        "running": "2.0.101652",
        "verdict": verdict,
        "held": held,
        "since": 1000,
        "latest": latest.map(|version| json!({
            "version": version,
            "required": false,
            "checked_at": 1000,
        })),
    }))
    .unwrap()
}
