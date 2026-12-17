use std::collections::BTreeMap;

use plumecord_discovery::compat::{
    LaunchKind, Status, UPDATE_CHECK_FAILED, UPDATE_NOT_INSTALLED, UPDATE_ROLLED_BACK,
    UpdateOutcome,
};
use plumecord_discovery::hold::{HoldState, MAX_HOLD, Verdict};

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

#[must_use]
pub fn hold_line(state: &HoldState, now: u64) -> String {
    let newer = state
        .latest
        .as_ref()
        .filter(|latest| latest.version > state.running)
        .map(|latest| &latest.version);
    let newest = newer.map_or_else(
        || "a newer build".to_owned(),
        |build| format!("build {build}"),
    );
    match state.verdict {
        Verdict::Off => "Not held. Discord updates itself as usual".to_owned(),
        Verdict::Asked => "Discord is updating itself on this start, as you asked".to_owned(),
        Verdict::Required => format!("Discord requires {newest}, so it updates itself"),
        Verdict::Expired => "This Discord build expired, so it updates itself".to_owned(),
        Verdict::TimedOut => format!(
            "Held for {} days, the limit, so Discord updates itself now",
            MAX_HOLD.as_secs() / DAY
        ),
        Verdict::Holding | Verdict::Offer if !state.held => {
            "Not held on this start, because Discord runs without Plumecord".to_owned()
        }
        Verdict::Offer => format!(
            "Plumecord supports Discord {newest} now. Press Update Discord to restart it with its own updater on"
        ),
        Verdict::Holding => newer.map_or_else(
            || {
                format!(
                    "Discord {} is the newest build. Newer ones wait until Plumecord supports them",
                    state.running
                )
            },
            |build| {
                let left = (state.since + MAX_HOLD.as_secs()).saturating_sub(now);
                format!(
                    "Discord {build} is out and waits until Plumecord supports it, at most {} more days",
                    left.div_ceil(DAY)
                )
            },
        ),
    }
}

const DAY: u64 = 24 * 60 * 60;
