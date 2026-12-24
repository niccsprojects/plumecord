use plumecord_discovery::compat::{
    Status, UPDATE_CHECK_FAILED, UPDATE_NOT_INSTALLED, UPDATE_ROLLED_BACK, UPDATES_BY_SETUP,
};
use std::sync::atomic::AtomicBool;

use plumecord_discovery::hold::{HoldState, Verdict};
use plumecord_settings_ui::status::{
    HOLD_NOTICE_TITLE, MOVE_OFF, STATUS_KEY, build_line, by_setup, hold_line, hold_notice,
    parse_status, update_line,
};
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
        "Plumecord 0.2.0 was just installed"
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
fn a_missing_update_address_does_not_look_like_a_fault() {
    let mut unchecked = status("unchecked", "inject");
    UPDATES_BY_SETUP.clone_into(&mut unchecked.detail);
    assert_eq!(
        update_line(&unchecked, "0.2.0"),
        "Plumecord 0.2.0. New versions come as a setup for now"
    );
    assert!(by_setup(Some(&unchecked)));
    assert!(!by_setup(Some(&status("unchecked", "inject"))));
    assert!(!by_setup(None));
}

#[test]
fn a_start_without_internet_does_not_look_like_a_fault() {
    let mut offline = status("failed", "inject");
    UPDATE_CHECK_FAILED.clone_into(&mut offline.detail);
    assert_eq!(
        update_line(&offline, "0.2.0"),
        "Plumecord 0.2.0, updates were not checked on this start"
    );
}

#[test]
fn a_held_discord_is_no_news_without_an_update_address() {
    let waiting = held("holding", true, Some("2.0.101700"));
    let mut by_setup = status("unchecked", "inject");
    UPDATES_BY_SETUP.clone_into(&mut by_setup.detail);
    let shown = AtomicBool::new(false);
    for quiet in [
        by_setup,
        status("failed", "inject"),
        status("off", "inject"),
        status("updated", "inject"),
    ] {
        assert_eq!(hold_notice(&waiting, Some(&quiet), &shown), None);
        let expired = held("expired", true, Some("2.0.101700"));
        assert!(hold_notice(&expired, Some(&quiet), &AtomicBool::new(false)).is_some());
    }
    assert_eq!(hold_notice(&waiting, None, &shown), None);
}

#[test]
fn failed_update_shows_no_raw_error() {
    let mut failed = status("failed", "inject");
    for cause in [UPDATE_ROLLED_BACK, UPDATE_NOT_INSTALLED] {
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
        "Plumecord 0.1.0-alpha.19 was just installed"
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
        "latest": latest.map(|version| json!({
            "version": version,
            "checked_at": 1000,
        })),
    }))
    .unwrap()
}

#[test]
fn the_hold_line_says_what_is_held_and_what_waits() {
    assert_eq!(
        hold_line(&held("holding", true, Some("2.0.101700"))),
        "Held at Discord 2.0.101652. Discord 2.0.101700 waits until Plumecord supports it"
    );
    assert_eq!(
        hold_line(&held("holding", true, Some("2.0.101652"))),
        "Discord 2.0.101652 is the newest build. Newer builds wait until Plumecord supports them"
    );
    assert_eq!(
        hold_line(&held("holding", true, None)),
        "Discord 2.0.101652 is the newest build. Newer builds wait until Plumecord supports them"
    );
    assert_eq!(
        hold_line(&held("supported", false, Some("2.0.101700"))),
        "Plumecord supports Discord 2.0.101700, so Discord updates itself"
    );
    assert_eq!(
        hold_line(&held("expired", true, Some("2.0.101700"))),
        "Discord 2.0.101652 has expired. Discord 2.0.101700 waits until Plumecord supports it"
    );
    assert_eq!(
        hold_line(&held("holding", false, Some("2.0.101700"))),
        "Not held on this start, because Discord runs without Plumecord"
    );
    let mut moved = held("moved-off", false, Some("2.0.101700"));
    moved.moved_off = Some(moved.running.clone());
    assert_eq!(
        hold_line(&moved),
        "Moved off Plumecord until it supports Discord 2.0.101700"
    );
    moved.latest = None;
    assert_eq!(
        hold_line(&moved),
        "Moved off Plumecord until it supports a newer Discord build"
    );
    for (verdict, on) in [
        ("off", false),
        ("supported", false),
        ("expired", false),
        ("holding", false),
        ("moved-off", false),
    ] {
        let line = hold_line(&held(verdict, on, Some("2.0.101700")));
        assert!(!line.is_empty() && !line.ends_with('.'), "{line}");
    }
    for verdict in ["offer", "asked", "required", "timed-out"] {
        assert!(
            serde_json::from_value::<Verdict>(json!(verdict)).is_err(),
            "{verdict}"
        );
    }
}

#[test]
fn the_hold_notice_shows_once_per_start() {
    let shown = AtomicBool::new(false);
    let current = status("current", "inject");
    let current = Some(&current);
    assert_eq!(
        hold_notice(&held("holding", true, Some("2.0.101652")), current, &shown),
        None
    );
    assert_eq!(
        hold_notice(&held("holding", false, Some("2.0.101700")), current, &shown),
        None
    );
    assert_eq!(
        hold_notice(&held("holding", true, Some("2.0.101700")), current, &shown).as_deref(),
        Some("Plumecord will update Discord once it supports the new version.")
    );
    assert_eq!(
        hold_notice(&held("holding", true, Some("2.0.101700")), current, &shown),
        None
    );
    assert_eq!(
        hold_notice(&held("expired", true, None), None, &AtomicBool::new(false)).as_deref(),
        Some(
            "Discord 2.0.101652 has expired, and Plumecord does not support a newer one yet. Update now to use Discord without Plumecord until it does."
        )
    );
    assert_eq!(HOLD_NOTICE_TITLE, "Discord update waiting");
    assert_eq!(MOVE_OFF, "Update now without Plumecord");
}
