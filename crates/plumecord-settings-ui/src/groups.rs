use plumecord_manifest::{Index, Module};

pub const GROUPS: [(&str, &str); 23] = [
    ("message-logger", ""),
    ("look-feel", ""),
    ("music", ""),
    ("user-display", "User Display"),
    ("sidebar", "Sidebar"),
    ("composer-commands", "Composer & Commands"),
    ("message-actions", ""),
    ("expressions", "Expressions"),
    ("media-viewer", "Media Viewer"),
    ("links-embeds", "Links & Embeds"),
    ("voice-essentials", "Voice Essentials"),
    ("notifications-pings", ""),
    ("status-presence", "Status & Presence"),
    ("sound-studio", "Sound Studio"),
    ("privacy-shield", "Privacy Shield"),
    ("declutter", "Declutter"),
    ("filters-blocking", ""),
    ("profiles-friends", ""),
    ("server-tools", ""),
    ("reading", "Reading"),
    ("command-palette", "Command Palette"),
    ("uploads", ""),
    ("streaming-clips", ""),
];

fn position(id: &str) -> usize {
    GROUPS
        .iter()
        .position(|(group, _)| *group == id)
        .unwrap_or(GROUPS.len())
}

#[must_use]
pub fn sorted(index: &Index) -> Vec<&Module> {
    let mut modules: Vec<&Module> = index.modules.iter().collect();
    modules.sort_by_key(|module| position(module.id.as_str()));
    modules
}

#[must_use]
pub fn old_name(id: &str) -> &'static str {
    GROUPS
        .iter()
        .find(|(group, _)| *group == id)
        .map_or("", |(_, name)| name)
}
