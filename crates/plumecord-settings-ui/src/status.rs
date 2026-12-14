use std::collections::BTreeMap;

use plumecord_discovery::compat::{
    LaunchKind, Status, UPDATE_CHECK_FAILED, UPDATE_NOT_INSTALLED, UPDATE_ROLLED_BACK,
    UpdateOutcome,
};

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
