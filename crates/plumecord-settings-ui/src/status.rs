use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use plumecord_discovery::compat::{
    LaunchKind, Status, UPDATE_CHECK_FAILED, UPDATE_NOT_INSTALLED, UPDATE_ROLLED_BACK,
    UPDATES_BY_SETUP, UpdateOutcome,
};
use plumecord_discovery::hold::{HoldState, Verdict};

pub const STATUS_KEY: &str = "plumecord:status";

#[must_use]
pub fn parse_status(json: &str) -> BTreeMap<String, String> {
    serde_json::from_str(json).unwrap_or_default()
}

#[must_use]
pub fn update_line(status: &Status, installed: &str) -> String {
    if status.restart_pending {
        return format!("Restart Discord to finish the update to {installed}");
    }
    match status.update {
        UpdateOutcome::Current => format!("Plumecord {installed} is up to date"),
        UpdateOutcome::Updated => format!("Updated to {installed}"),
        UpdateOutcome::Failed => match status.detail.as_str() {
            cause @ (UPDATE_CHECK_FAILED | UPDATE_ROLLED_BACK | UPDATE_NOT_INSTALLED) => {
                format!("Update failed. {cause}")
            }
            _ => "Update failed".to_owned(),
        },
        UpdateOutcome::Off => format!("Plumecord {installed}, updates are off"),
        UpdateOutcome::Unpinned => {
            format!("Plumecord {installed}, this build does not check for updates")
        }
        UpdateOutcome::Unchecked if status.detail == UPDATES_BY_SETUP => {
            format!("Plumecord {installed}. {UPDATES_BY_SETUP}")
        }
        UpdateOutcome::Unchecked => {
            format!("Plumecord {installed}, updates were not checked on this start")
        }
    }
}

#[must_use]
pub fn build_line(status: &Status) -> String {
    let state = match status.launch {
        LaunchKind::Inject => "supported",
        LaunchKind::Unsupported => "waiting for support",
        LaunchKind::BootGuard => "started without Plumecord after a failed start",
        LaunchKind::Quarantined => "started without Plumecord after two failed starts",
        LaunchKind::Asked => "started without Plumecord",
    };
    format!("Discord {}, {state}", status.discord)
}

pub const HOLD_NOTICE_TITLE: &str = "Discord update waiting";
pub const MOVE_OFF: &str = "Update now without Plumecord";
pub const DISMISS: &str = "Dismiss";
const WILL_UPDATE: &str = "Plumecord will update Discord once it supports the new version.";

#[must_use]
pub fn hold_notice(state: &HoldState, shown: &AtomicBool) -> Option<String> {
    if !state.waiting() || shown.swap(true, Ordering::AcqRel) {
        return None;
    }
    Some(if state.verdict == Verdict::Expired {
        format!(
            "Discord {} has expired. {WILL_UPDATE} Update now to keep using Discord without Plumecord until then.",
            state.running
        )
    } else {
        WILL_UPDATE.to_owned()
    })
}

#[must_use]
pub fn hold_line(state: &HoldState) -> String {
    let running = &state.running;
    let waits = state.newer().map_or_else(
        || "Its update waits until Plumecord supports it".to_owned(),
        |newest| format!("Discord {newest} waits until Plumecord supports it"),
    );
    match state.verdict {
        Verdict::Off => "Not held. Discord updates itself as usual".to_owned(),
        Verdict::MovedOff => {
            let target = state
                .latest
                .as_ref()
                .map(|latest| &latest.version)
                .filter(|newest| *newest > running)
                .unwrap_or(running);
            if state.moved_off.as_ref().is_some_and(|left| target <= left) {
                "Moved off Plumecord until it supports a newer Discord build".to_owned()
            } else {
                format!("Moved off Plumecord until it supports Discord {target}")
            }
        }
        Verdict::Supported => state.newer().map_or_else(
            || "Plumecord supports Discord's newest build, so Discord updates itself".to_owned(),
            |newest| format!("Plumecord supports Discord {newest}, so Discord updates itself"),
        ),
        Verdict::Holding | Verdict::Expired if !state.held => {
            "Not held on this start, because Discord runs without Plumecord".to_owned()
        }
        Verdict::Expired => format!("Discord {running} has expired. {waits}"),
        Verdict::Holding => state.newer().map_or_else(
            || {
                format!(
                    "Discord {running} is the newest build. Newer builds wait until Plumecord supports them"
                )
            },
            |newest| {
                format!("Held at Discord {running}. Discord {newest} waits until Plumecord supports it")
            },
        ),
    }
}
