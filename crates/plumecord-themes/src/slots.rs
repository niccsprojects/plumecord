pub const COLORS: &[&str] = &[
    "palette.background",
    "palette.surface",
    "palette.text",
    "palette.accent",
    "palette.border",
    "text.normal",
    "text.muted",
    "text.strong",
    "text.link",
    "text.on-accent",
    "accent.hover",
    "accent.active",
    "status.online",
    "status.idle",
    "status.dnd",
    "status.offline",
    "status.streaming",
    "status.danger",
    "status.warning",
    "status.success",
    "status.info",
    "mentions.background",
    "mentions.bar",
    "mentions.hover",
    "mentions.pill",
    "mentions.pill-text",
    "chat.background",
    "chat.header",
    "chat.input",
    "chat.input-text",
    "chat.message-hover",
    "chat.divider",
    "chat.code",
    "chat.embed",
    "sidebar.background",
    "sidebar.header",
    "sidebar.channel",
    "sidebar.channel-hover",
    "sidebar.channel-selected",
    "sidebar.category",
    "sidebar.user-panel",
    "server-list.background",
    "server-list.icon",
    "server-list.pill",
    "server-list.folder",
    "member-list.background",
    "member-list.hover",
    "member-list.header",
    "popouts.background",
    "popouts.border",
    "popouts.menu",
    "popouts.menu-hover",
    "popouts.tooltip",
    "settings.background",
    "settings.sidebar",
    "settings.card",
    "titlebar.background",
    "titlebar.text",
    "buttons.primary",
    "buttons.secondary",
    "buttons.danger",
    "scrollbar.thumb",
    "scrollbar.track",
];

pub const CORNERS: [&str; 8] = [
    "header",
    "chat-input",
    "popouts",
    "buttons",
    "cards",
    "avatars",
    "server-icons",
    "panels",
];

pub const HIDEABLE: &[&str] = &[
    "channel-topic",
    "composer-gift",
    "titlebar-help",
    "user-panel-settings",
];

#[must_use]
pub fn is_color_slot(key: &str) -> bool {
    COLORS.contains(&key)
}

pub(crate) fn color_tables() -> impl Iterator<Item = &'static str> {
    let mut last = "";
    COLORS.iter().filter_map(move |key| {
        let table = key.split_once('.').map_or(*key, |(table, _)| table);
        (table != last).then(|| {
            last = table;
            table
        })
    })
}
