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
        UpdateOutcome::Updated => format!("Plumecord {installed} was just installed"),
        UpdateOutcome::Failed => match status.detail.as_str() {
            UPDATE_CHECK_FAILED => not_checked(installed),
            cause @ (UPDATE_ROLLED_BACK | UPDATE_NOT_INSTALLED) => {
                format!("Update failed. {cause}")
            }
            _ => "Update failed".to_owned(),
        },
        UpdateOutcome::Off => format!("Plumecord {installed}, updates are off"),
        UpdateOutcome::Unpinned => {
            format!("Plumecord {installed}, this version does not check for updates")
        }
        UpdateOutcome::Unchecked if status.detail == UPDATES_BY_SETUP => {
            format!("Plumecord {installed}. {UPDATES_BY_SETUP}")
        }
        UpdateOutcome::Unchecked => not_checked(installed),
    }
}

fn not_checked(installed: &str) -> String {
    format!("Plumecord {installed}, updates were not checked this time")
}

#[must_use]
pub fn by_setup(status: Option<&Status>) -> bool {
    status.is_some_and(|status| {
        status.update == UpdateOutcome::Unchecked && status.detail == UPDATES_BY_SETUP
    })
}

#[must_use]
pub fn build_line(status: &Status, listed: bool) -> String {
    let state = match status.launch {
        LaunchKind::Inject if !listed => {
            "not tested with Plumecord yet, some features may be missing"
        }
        LaunchKind::Inject => "supported",
        LaunchKind::Unsupported => "waiting for support",
        LaunchKind::BootGuard => "started without Plumecord after a failed start",
        LaunchKind::Quarantined => "started without Plumecord after two failed starts",
        LaunchKind::Asked => "started without Plumecord",
    };
    format!("Discord {}, {state}", status.discord)
}

pub const HOLD_NOTICE_TITLE: &str = "Discord update waiting";
pub const MOVE_OFF: &str = "Update Now without Plumecord";
pub const DISMISS: &str = "Dismiss";
const WILL_UPDATE: &str = "Plumecord will update Discord once it supports the new version.";

#[must_use]
pub fn hold_notice(
    state: &HoldState,
    status: Option<&Status>,
    shown: &AtomicBool,
) -> Option<String> {
    let expired = state.verdict == Verdict::Expired;
    let updates_come = status.is_some_and(|status| status.update == UpdateOutcome::Current);
    if state.door.is_some()
        || !state.waiting()
        || !(expired || updates_come)
        || shown.swap(true, Ordering::AcqRel)
    {
        return None;
    }
    Some(if expired {
        format!(
            "Discord {} has expired, and Plumecord does not support a newer one yet. Update now to use Discord without Plumecord until it does.",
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
        Verdict::Off => "Discord updates itself as usual".to_owned(),
        Verdict::MovedOff => {
            let target = state
                .latest
                .as_ref()
                .map(|latest| &latest.version)
                .filter(|newest| *newest > running)
                .unwrap_or(running);
            if state.moved_off.as_ref().is_some_and(|left| target <= left) {
                "Running without Plumecord until it supports a newer Discord".to_owned()
            } else {
                format!("Running without Plumecord until it supports Discord {target}")
            }
        }
        Verdict::Supported => state.newer().map_or_else(
            || "Plumecord supports the newest Discord, so Discord updates itself".to_owned(),
            |newest| format!("Plumecord supports Discord {newest}, so Discord updates itself"),
        ),
        Verdict::Holding | Verdict::Expired if !state.held => {
            "Discord runs without Plumecord and updates itself this time".to_owned()
        }
        Verdict::Open => {
            "Discord may update itself once now. After that it waits for the next Plumecord update"
                .to_owned()
        }
        Verdict::Holding if state.door.is_some() => {
            let unfit = state.door.as_ref().and_then(|door| door.unfit.as_ref());
            match (unfit.filter(|unfit| *unfit > running), state.newer()) {
                (Some(unfit), _) => format!(
                    "Staying on Discord {running}, as Plumecord doesn't work with {unfit} yet"
                ),
                (None, Some(newest)) => format!(
                    "Staying on Discord {running}. {newest} waits for the next Plumecord update"
                ),
                (None, None) => format!(
                    "Discord {running} is the newest. Newer ones wait for the next Plumecord update"
                ),
            }
        }
        Verdict::Expired => format!("Discord {running} has expired. {waits}"),
        Verdict::Holding if state.latest.is_none() => {
            format!("Staying on Discord {running} until Plumecord supports a newer one")
        }
        Verdict::Holding => state.newer().map_or_else(
            || {
                format!(
                    "Discord {running} is the newest. Newer ones wait until Plumecord supports them"
                )
            },
            |newest| {
                format!("Staying on Discord {running}. Discord {newest} waits until Plumecord supports it")
            },
        ),
    }
}
