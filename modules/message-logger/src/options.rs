use crate::sunbird::plugin::settings::{Spec, Value};
use crate::sunbird::plugin::{settings, storage};
use crate::{FromJson as _, Toggle, fields, host, looks};

pub const IGNORED: &str = "ignored:";
pub const KEEP_DELETED: &str = "keepDeleted";
pub const KEEP_EDITS: &str = "keepEdits";
pub const INLINE_EDITS: &str = "inlineEdits";
pub const SHOW_DIFFS: &str = "showEditDiffs";
pub const SEPARATED_DIFFS: &str = "separatedDiffs";
const KEEP_ATTACHMENTS: &str = "keepAttachments";
pub const IGNORE_BOTS: &str = "ignoreBots";
pub const IGNORE_SELF: &str = "ignoreSelf";
pub const IGNORE_SELF_EDITS: &str = "ignoreSelfEdits";
pub const IGNORE_USERS: &str = "ignoreUsers";
pub const IGNORE_CHANNELS: &str = "ignoreChannels";
pub const IGNORE_GUILDS: &str = "ignoreGuilds";
pub const IGNORE_MUTED: &str = "ignoreMuted";
pub const KEEP_ACROSS_RESTARTS: &str = "keepAcrossRestarts";
const DAYS_TO_KEEP: &str = "daysToKeep";
pub const EXPORT_LOG: &str = "exportLog";
pub const CLEAR_SAVED: &str = "clearSaved";
pub const SAVE_LOG: &str = "saveLog";
pub const READ_LOG: &str = "readLog";
pub const NOTIFY_GHOST_PINGS: &str = "notifyGhostPings";
const DAYS_DEFAULT: f64 = 30.0;
pub const SORT_NEWEST: &str = "sortNewest";
pub const SHOW_BUTTON: &str = "showLogsButton";
pub const PER_PAGE: &str = "logsPerPage";
pub const IGNORE_WEBHOOKS: &str = "ignoreWebhooks";
pub const ALWAYS_DMS: &str = "alwaysLogDirectMessages";
pub const ALWAYS_CURRENT: &str = "alwaysLogCurrentChannel";
pub const ALWAYS_LOG: &str = "whitelistedIds";
pub const NEVER_LOG: &str = "blacklistedIds";

const SWITCHES: [(&str, &str, &str, bool); 18] = [
    (KEEP_DELETED, "Keep deleted messages", "Shown in red", true),
    (
        KEEP_EDITS,
        "Keep edit history",
        "What a message said before each edit",
        true,
    ),
    (
        INLINE_EDITS,
        "Edits under the message",
        "Earlier versions show in the chat. When off, click (edited) to see them",
        true,
    ),
    (
        SHOW_DIFFS,
        "Mark what an edit changed",
        "Strikes out what an edit took away and underlines what is new",
        false,
    ),
    (
        SEPARATED_DIFFS,
        "Old and new on their own lines",
        "The first and the current version, each on a line. Needs Mark what an edit changed",
        false,
    ),
    (
        KEEP_ATTACHMENTS,
        "Keep removed attachments",
        "Files someone takes off a message stay visible",
        true,
    ),
    (
        IGNORE_BOTS,
        "Ignore bots",
        "Their deleted and edited messages are not kept",
        true,
    ),
    (
        IGNORE_SELF,
        "Ignore my messages",
        "What you delete or edit yourself is not kept",
        true,
    ),
    (
        IGNORE_SELF_EDITS,
        "Ignore my edits",
        "With Ignore my messages off, keeps only what you delete",
        false,
    ),
    (
        IGNORE_MUTED,
        "Ignore muted channels",
        "Muted servers, categories and threads too. Ghost pings still show",
        false,
    ),
    (
        KEEP_ACROSS_RESTARTS,
        "Keep history across restarts",
        "Saved on this PC. Turning this off erases the saved history",
        true,
    ),
    (
        NOTIFY_GHOST_PINGS,
        "Banner for ghost pings",
        "When someone deletes a message that mentioned you",
        false,
    ),
    (
        looks::COLLAPSE,
        "Collapse deleted messages",
        "Into one row, as Discord does with blocked ones",
        false,
    ),
    (SORT_NEWEST, "Newest first", "Order of the log window", true),
    (
        SHOW_BUTTON,
        "Log button",
        "Opens the log from the bar over the chat",
        true,
    ),
    (
        IGNORE_WEBHOOKS,
        "Ignore webhooks",
        "Their deleted and edited messages are not kept",
        false,
    ),
    (ALWAYS_DMS, "Always log DMs", "Even ones you muted", true),
    (
        ALWAYS_CURRENT,
        "Always log the open channel",
        "Even if you muted it",
        true,
    ),
];

const LISTS: [(&str, &str, &str); 3] = [
    (
        IGNORE_USERS,
        "Ignored users",
        "User IDs, separated by commas. Adds to Never logged",
    ),
    (
        IGNORE_CHANNELS,
        "Ignored channels",
        "Channel or category IDs, threads count too. Adds to Never logged",
    ),
    (
        IGNORE_GUILDS,
        "Ignored servers",
        "Server IDs, separated by commas. Adds to Never logged",
    ),
];

fn switch_spec(&(key, title, description, default): &(&str, &str, &str, bool)) -> Spec {
    fields::switch(key, title, description, default)
}

pub fn settings_page() -> Vec<Spec> {
    let mut specs = vec![switch_spec(&SWITCHES[0]), looks::style_spec()];
    specs.push(switch_spec(&SWITCHES[12]));
    specs.extend(SWITCHES[1..10].iter().map(switch_spec));
    specs.extend(
        LISTS
            .iter()
            .map(|&(key, title, description)| fields::text(key, title, description, "")),
    );
    specs.push(switch_spec(&SWITCHES[10]));
    specs.push(fields::number(
        DAYS_TO_KEEP,
        "Days to keep saved history",
        "0 keeps it until the space for it is full",
        DAYS_DEFAULT,
    ));
    specs.extend(SWITCHES[13..15].iter().map(switch_spec));
    specs.push(fields::number(
        PER_PAGE,
        "Messages per page",
        "How many the log window shows at once",
        50.0,
    ));
    specs.push(switch_spec(&SWITCHES[11]));
    specs.extend(SWITCHES[15..].iter().map(switch_spec));
    specs.extend([
        fields::text(
            ALWAYS_LOG,
            "Always logged",
            "IDs kept even with Ignore bots or Ignore muted channels on",
            "",
        ),
        fields::text(
            NEVER_LOG,
            "Never logged",
            "User, channel or server IDs. Adds to the Ignored lists",
            "",
        ),
        fields::button(
            EXPORT_LOG,
            "Copy log as JSON",
            "Everything kept for this account, to your clipboard",
        ),
        fields::button(
            SAVE_LOG,
            "Save log to a file",
            "Everything kept for this account, where you choose",
        ),
        fields::button(
            READ_LOG,
            "Add a log from a file",
            "One saved here or by MessageLoggerEnhanced. What is already kept stays",
        ),
        fields::button(
            CLEAR_SAVED,
            "Clear log",
            "Deletes everything kept for this account on this PC",
        ),
    ]);
    specs
}

pub fn switch(key: &str) -> bool {
    match settings::get(key) {
        Value::Switch(on) => on,
        _ => SWITCHES
            .iter()
            .any(|&(name, _, _, default)| name == key && default),
    }
}

pub fn menu_ignored(key: &str) -> String {
    storage::get(&format!("{IGNORED}{key}"))
        .as_deref()
        .and_then(String::parse)
        .unwrap_or_default()
}

pub fn ignore_list(key: &str) -> String {
    format!("{} {}", fields::text_of(key), menu_ignored(key))
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per switch on the settings page"
)]
pub struct Options {
    pub keep_deleted: bool,
    pub keep_edits: bool,
    pub keep_attachments: bool,
    pub ignore_bots: bool,
    pub ignore_self: bool,
    pub ignore_self_edits: bool,
    pub ignore_muted: bool,
    pub keep_pings: bool,
    pub ignore_users: String,
    pub ignore_channels: String,
    pub ignore_guilds: String,
    pub ignore_webhooks: bool,
    pub always_log: String,
    pub never_log: String,
    pub keep_across_restarts: bool,
    pub days_to_keep: f64,
}

impl Options {
    pub fn load() -> Self {
        let window = host::wanted(Toggle::MessageLoggerEnhanced);
        let list = |key| {
            if window {
                ignore_list(key)
            } else {
                String::new()
            }
        };
        Self {
            keep_deleted: switch(KEEP_DELETED),
            keep_edits: switch(KEEP_EDITS),
            keep_attachments: switch(KEEP_ATTACHMENTS),
            ignore_bots: switch(IGNORE_BOTS),
            ignore_self: switch(IGNORE_SELF),
            ignore_self_edits: switch(IGNORE_SELF_EDITS),
            ignore_muted: switch(IGNORE_MUTED),
            keep_pings: window && switch(IGNORE_MUTED),
            ignore_users: ignore_list(IGNORE_USERS),
            ignore_channels: ignore_list(IGNORE_CHANNELS),
            ignore_guilds: ignore_list(IGNORE_GUILDS),
            ignore_webhooks: window && switch(IGNORE_WEBHOOKS),
            always_log: list(ALWAYS_LOG),
            never_log: list(NEVER_LOG),
            keep_across_restarts: switch(KEEP_ACROSS_RESTARTS),
            days_to_keep: match settings::get(DAYS_TO_KEEP) {
                Value::Number(days) => days,
                _ => DAYS_DEFAULT,
            },
        }
    }
}
