use std::collections::BTreeMap;

use plumecord_discovery::compat::{LaunchKind, Status, UpdateOutcome};

pub const STATUS_KEY: &str = "plumecord:status";

#[must_use]
pub fn parse_status(json: &str) -> BTreeMap<String, String> {
    serde_json::from_str(json).unwrap_or_default()
}

#[must_use]
pub fn update_line(status: &Status, installed: &str) -> String {
    match status.update {
        UpdateOutcome::Current => format!("Plumecord {installed} is up to date"),
        UpdateOutcome::Updated => format!("Updated to {installed}"),
        UpdateOutcome::Failed => format!("Update check failed: {}", status.detail),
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
