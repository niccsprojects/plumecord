use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    ElementRules,
    Fonts,
    Gradients,
    Wallpaper,
}

impl fmt::Display for Cap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ElementRules => "Area and layout rules are off on this Discord version",
            Self::Fonts => "Font changes are off on this Discord version",
            Self::Gradients => "Gradients are off on this Discord version",
            Self::Wallpaper => "Wallpapers are off on this Discord version",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoHook,
    Later,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoHook => "This Discord version has no place for this",
            Self::Later => "Not in Plumecord yet",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Yes,
    Needs(Cap),
    No(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub key: &'static str,
    pub label: &'static str,
    pub tokens: &'static [&'static str],
    pub rules: &'static [(&'static str, &'static str)],
    pub support: Support,
}

const fn yes(key: &'static str, label: &'static str, tokens: &'static [&'static str]) -> Slot {
    Slot {
        key,
        label,
        tokens,
        rules: &[],
        support: Support::Yes,
    }
}

const fn rules(
    key: &'static str,
    label: &'static str,
    rules: &'static [(&'static str, &'static str)],
) -> Slot {
    Slot {
        key,
        label,
        tokens: &[],
        rules,
        support: Support::Needs(Cap::ElementRules),
    }
}

const fn needs(key: &'static str, label: &'static str, cap: Cap) -> Slot {
    Slot {
        key,
        label,
        tokens: &[],
        rules: &[],
        support: Support::Needs(cap),
    }
}

const fn no(key: &'static str, label: &'static str) -> Slot {
    Slot {
        key,
        label,
        tokens: &[],
        rules: &[],
        support: Support::No(Why::NoHook),
    }
}

const RAIL: &str = "#rail";
const PANELS: [&str; 3] = ["#sidebar-nav", "#chat-pane", "#app-right-side-panel"];

pub const SLOTS: &[Slot] = &[
    yes("palette.background", "Background", &[]),
    yes(
        "palette.surface",
        "Surfaces",
        &[
            "background-surface-high",
            "background-surface-higher",
            "background-surface-highest",
            "card-background-default",
            "card-secondary-bg",
            "modal-background",
            "background-accent",
        ],
    ),
    yes(
        "palette.text",
        "Text",
        &["text-default", "interactive-text-default", "icon-default"],
    ),
    yes(
        "palette.accent",
        "Accent",
        &[
            "background-brand",
            "text-brand",
            "control-brand-foreground-new",
            "icon-brand",
            "control-primary-background-default",
            "border-focus",
            "input-border-active",
            "redesign-input-control-selected",
            "chat-input-send-button-active-background",
            "interactive-accent-background-hover",
            "interactive-accent-background-selected",
            "switch-background-selected-default",
            "switch-thumb-icon-active",
            "checkbox-background-selected-default",
            "radio-background-selected-default",
            "radio-foreground-active",
            "slider-indicator-background",
            "progressbar-indicator-background",
            "activity-timebar-progress-background",
            "tabs-indicator-default",
            "togglebutton-border-selected",
            "reaction-border-reacted-default",
            "badge-primary-background",
            "badge-primary-border",
            "button-outline-brand-background-hover",
            "standard-tab-gradient-center",
        ],
    ),
    yes(
        "palette.border",
        "Borders",
        &[
            "border-subtle",
            "border-normal",
            "border-strong",
            "border-muted",
            "chat-border",
            "app-frame-border",
        ],
    ),
    yes(
        "text.normal",
        "Normal text",
        &["text-default", "interactive-text-default"],
    ),
    yes(
        "text.muted",
        "Muted text",
        &[
            "text-muted",
            "text-subtle",
            "icon-muted",
            "channels-default",
            "chat-text-muted",
            "input-placeholder-text-default",
        ],
    ),
    yes(
        "text.strong",
        "Strong text",
        &[
            "text-strong",
            "interactive-text-active",
            "icon-strong",
            "redesign-channel-name-text",
        ],
    ),
    yes(
        "text.link",
        "Links",
        &["text-link", "icon-link", "text-code-link"],
    ),
    yes(
        "text.on-accent",
        "Text on accent",
        &[
            "control-primary-text-default",
            "control-primary-text-hover",
            "control-primary-text-active",
            "control-primary-icon-default",
            "control-primary-icon-hover",
            "control-primary-icon-active",
            "control-brand-foreground",
            "chat-input-send-button-icon-active-tint",
            "badge-primary-text",
        ],
    ),
    yes(
        "accent.hover",
        "Accent hover",
        &[
            "control-primary-background-hover",
            "switch-background-selected-hover",
            "checkbox-background-selected-hover",
            "radio-background-selected-hover",
        ],
    ),
    yes(
        "accent.active",
        "Accent pressed",
        &[
            "control-primary-background-active",
            "interactive-accent-background-active",
            "switch-background-active",
            "checkbox-background-active",
            "radio-background-active",
            "button-outline-brand-border-active",
        ],
    ),
    yes(
        "status.online",
        "Online",
        &["icon-status-online", "text-status-online", "status-online"],
    ),
    yes(
        "status.idle",
        "Idle",
        &["icon-status-idle", "text-status-idle"],
    ),
    yes(
        "status.dnd",
        "Do Not Disturb",
        &["icon-status-dnd", "text-status-dnd"],
    ),
    yes(
        "status.offline",
        "Offline",
        &["icon-status-offline", "text-status-offline"],
    ),
    no("status.streaming", "Streaming"),
    yes(
        "status.danger",
        "Danger",
        &[
            "status-danger",
            "text-feedback-critical",
            "icon-feedback-critical",
            "border-feedback-critical",
        ],
    ),
    yes(
        "status.warning",
        "Warning",
        &[
            "status-warning",
            "text-feedback-warning",
            "icon-feedback-warning",
            "border-feedback-warning",
        ],
    ),
    yes(
        "status.success",
        "Success",
        &[
            "status-positive",
            "text-feedback-positive",
            "icon-feedback-positive",
            "border-feedback-positive",
        ],
    ),
    yes(
        "status.info",
        "Info",
        &[
            "text-feedback-info",
            "icon-feedback-info",
            "border-feedback-info",
        ],
    ),
    yes(
        "mentions.background",
        "Mentions",
        &["message-mentioned-background-default"],
    ),
    no("mentions.bar", "Mention bar"),
    yes(
        "mentions.hover",
        "Mention hover",
        &["message-mentioned-background-hover"],
    ),
    yes("mentions.pill", "Mention pills", &["mention-background"]),
    yes(
        "mentions.pill-text",
        "Mention pill text",
        &["mention-foreground"],
    ),
    yes(
        "chat.background",
        "Chat background",
        &[
            "chat-background-default",
            "background-base-low",
            "chat-background",
            "chat-banner-bg",
        ],
    ),
    rules(
        "chat.header",
        "Chat header",
        &[("#channel-header", "background")],
    ),
    yes(
        "chat.input",
        "Message box",
        &[
            "chat-input-background",
            "channeltextarea-background",
            "redesign-chat-input-background",
        ],
    ),
    yes(
        "chat.input-text",
        "Message box text",
        &["input-text-default"],
    ),
    yes(
        "chat.message-hover",
        "Message hover",
        &["message-background-hover"],
    ),
    yes("chat.divider", "Chat dividers", &["chat-border"]),
    yes("chat.code", "Code blocks", &["background-code"]),
    yes(
        "chat.embed",
        "Embeds",
        &["embed-background", "embed-background-alternate"],
    ),
    yes(
        "sidebar.background",
        "Channel list background",
        &["background-base-lower"],
    ),
    rules(
        "sidebar.header",
        "Server header",
        &[("#guild-header-row", "background")],
    ),
    yes(
        "sidebar.channel",
        "Channel names",
        &[
            "channels-default",
            "channel-icon",
            "redesign-channel-name-muted-text",
        ],
    ),
    yes(
        "sidebar.channel-hover",
        "Channel hover",
        &["interactive-background-hover"],
    ),
    yes(
        "sidebar.channel-selected",
        "Selected channel",
        &["interactive-background-selected"],
    ),
    no("sidebar.category", "Category names"),
    rules(
        "sidebar.user-panel",
        "User panel",
        &[("#user-panels-host", "background")],
    ),
    yes(
        "server-list.background",
        "Server list background",
        &["background-base-lowest"],
    ),
    no("server-list.icon", "Server icons"),
    no("server-list.pill", "Server pills"),
    yes(
        "server-list.folder",
        "Server folders",
        &["guild-folder-background"],
    ),
    rules(
        "member-list.background",
        "Member list background",
        &[("#member-list-aside", "background")],
    ),
    yes(
        "member-list.hover",
        "Member hover",
        &["interactive-background-hover"],
    ),
    rules(
        "member-list.header",
        "Member list headings",
        &[("#member-list-heading", "color")],
    ),
    yes(
        "popouts.background",
        "Popouts",
        &["background-surface-high"],
    ),
    yes("popouts.border", "Popout borders", &["border-normal"]),
    yes("popouts.menu", "Menus", &["background-surface-higher"]),
    yes(
        "popouts.menu-hover",
        "Menu hover",
        &["interactive-background-hover"],
    ),
    yes(
        "popouts.tooltip",
        "Tooltips",
        &["background-surface-highest"],
    ),
    rules(
        "settings.background",
        "Settings background",
        &[
            ("#us-content", "background"),
            ("#settings-content-viewport", "background"),
        ],
    ),
    rules(
        "settings.sidebar",
        "Settings sidebar",
        &[
            ("#us-sidebar", "background"),
            ("#settings-sidebar", "background"),
        ],
    ),
    yes(
        "settings.card",
        "Settings cards",
        &[
            "card-background-default",
            "card-secondary-background-default",
        ],
    ),
    yes(
        "titlebar.background",
        "Title bar",
        &["app-frame-background"],
    ),
    rules(
        "titlebar.text",
        "Title bar text",
        &[("#app-title", "color")],
    ),
    yes(
        "buttons.primary",
        "Primary buttons",
        &["control-primary-background-default"],
    ),
    yes(
        "buttons.secondary",
        "Secondary buttons",
        &["control-secondary-background-default"],
    ),
    yes(
        "buttons.danger",
        "Danger buttons",
        &["control-critical-primary-background-default"],
    ),
    yes(
        "scrollbar.thumb",
        "Scrollbar",
        &["scrollbar-thin-thumb", "scrollbar-auto-thumb"],
    ),
    yes(
        "scrollbar.track",
        "Scrollbar track",
        &["scrollbar-thin-track", "scrollbar-auto-track"],
    ),
    yes("shape.radius", "Corner roundness", &[]),
    rules(
        "shape.corners.header",
        "Header corners",
        &[("#channel-header", "border-radius")],
    ),
    rules(
        "shape.corners.chat-input",
        "Message box corners",
        &[
            ("#composer-frame-border", "border-radius"),
            ("#composer-backing", "border-radius"),
        ],
    ),
    no("shape.corners.popouts", "Popout corners"),
    no("shape.corners.buttons", "Button corners"),
    no("shape.corners.cards", "Card corners"),
    rules(
        "shape.corners.avatars",
        "Avatar corners",
        &[
            ("#member-list-aside::image", "border-radius"),
            ("#chat-rows #msg-avatar::image", "border-radius"),
            ("#user-panel-avatar::image", "border-radius"),
        ],
    ),
    rules(
        "shape.corners.server-icons",
        "Server icon corners",
        &[("#rail-list::image", "border-radius")],
    ),
    rules("shape.corners.panels", "Panel corners", &[]),
    needs("type.font", "Font", Cap::Fonts),
    needs("type.code-font", "Code font", Cap::Fonts),
    no("type.size", "Text size"),
    no("density.messages", "Message spacing"),
    no("density.lists", "List spacing"),
    needs("wallpaper.image", "Wallpaper", Cap::Wallpaper),
    needs("wallpaper.data", "Wallpaper", Cap::Wallpaper),
    needs("wallpaper.area", "Wallpaper", Cap::Wallpaper),
    needs("wallpaper.fit", "Wallpaper", Cap::Wallpaper),
    needs("wallpaper.dim", "Wallpaper", Cap::Wallpaper),
    needs("wallpaper.blur", "Wallpaper", Cap::Wallpaper),
    needs("wallpaper.surfaces", "Wallpaper", Cap::Wallpaper),
    Slot {
        key: "effects.accent-gradient",
        label: "Accent gradient",
        tokens: &[],
        rules: &[],
        support: Support::No(Why::Later),
    },
    Slot {
        key: "effects.background-gradient",
        label: "Background gradient",
        tokens: &[],
        rules: &[("#app-body", "background")],
        support: Support::Needs(Cap::Gradients),
    },
    rules(
        "layout.panels",
        "Floating panels",
        &[
            ("#app-body", "background"),
            ("#app-body", "padding-inline-end"),
            (RAIL, "background"),
            (PANELS[0], "margin-block"),
            (PANELS[0], "margin-inline-start"),
            (PANELS[0], "border-radius"),
            (PANELS[0], "overflow"),
            (PANELS[0], "background"),
            (PANELS[1], "margin-block"),
            (PANELS[1], "margin-inline-start"),
            (PANELS[1], "border-radius"),
            (PANELS[1], "overflow"),
            (PANELS[1], "background"),
            (PANELS[2], "margin-block"),
            (PANELS[2], "margin-inline-start"),
            (PANELS[2], "border-radius"),
            (PANELS[2], "overflow"),
            (PANELS[2], "background"),
            ("#user-panels-card", "border-radius"),
        ],
    ),
    rules("layout.gap", "Panel gap", &[]),
    no("layout.server-list", "Server list side"),
    no("layout.member-list", "Member list side"),
    no("layout.channel-list-width", "Channel list width"),
    rules(
        "layout.member-list-width",
        "Member list width",
        &[
            ("#app-right-side-panel", "width"),
            ("#app-right-side-panel", "min-width"),
            ("#app-right-side-panel", "max-width"),
            ("#member-list-aside", "width"),
            ("#member-list-aside", "min-width"),
            ("#member-list-aside", "max-width"),
        ],
    ),
    rules(
        "layout.chat-max-width",
        "Chat width",
        &[
            ("#chat-messages", "max-width"),
            ("#chat-messages", "margin-inline"),
            ("#chat-messages", "width"),
            ("#chat-composer", "max-width"),
            ("#chat-composer", "margin-inline"),
            ("#chat-composer", "width"),
        ],
    ),
    no("layout.messages", "Compact messages"),
    rules(
        "layout.header.height",
        "Header height",
        &[
            ("#channel-header", "height"),
            ("#channel-header", "min-height"),
            ("#channel-header", "max-height"),
            ("#guild-header-row", "height"),
            ("#guild-header-row", "min-height"),
            ("#guild-header-row", "max-height"),
        ],
    ),
    rules(
        "layout.composer.floating",
        "Floating message box",
        &[
            ("#chat-composer", "margin"),
            ("#composer-frame-border", "border-radius"),
            ("#composer-frame-border", "border"),
        ],
    ),
    rules(
        "layout.hide.channel-topic",
        "Channel topic",
        &[("#channel-header-topic", "display")],
    ),
    rules(
        "layout.hide.composer-gift",
        "Gift button",
        &[("#gift-button-mount", "display")],
    ),
    rules(
        "layout.hide.titlebar-help",
        "Help button",
        &[("#help-link", "display")],
    ),
    rules(
        "layout.hide.user-panel-settings",
        "User settings button",
        &[("#user-panel-settings", "display")],
    ),
];

#[must_use]
pub fn slot(key: &str) -> Option<&'static Slot> {
    SLOTS.iter().find(|slot| slot.key == key)
}
