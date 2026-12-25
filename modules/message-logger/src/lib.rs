mod clearing;
mod files;
mod looks;
mod markup;
mod menus;
mod rules;
mod versions;
mod window;

use std::cell::{Cell as Flag, RefCell};
use std::collections::{HashMap, HashSet};

use exports::sunbird::plugin::rewrite_handler::Verdict;
use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Account, AccountScope, Status, Switchboard, ToggleSet as _, Unavailable};
use rules::{
    CAPS, Caps, Owner, Rows, SAVE_EVERY_MS, Size, Tab, attribute, clipped, elements, export,
    ghost_ping, instant, keep, owed, parse_ids, read_back, released, save_due, shown_to, toggled,
};
use sunbird::plugin::discord::{Endpoint, Interceptor, Method, Pattern, Request, Response, Route};
use sunbird::plugin::discord_write::intercept_responses;
use sunbird::plugin::entities::{Attachment, Body, Message, MessageFlags, User};
use sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use sunbird::plugin::host::{current_user, defer, now, running_on, sleep};
use sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::rewrite::{enqueue, intercept, set_raw_json};
use sunbird::plugin::settings::{self, Kind, Spec, SwitchSpec, Value};
use sunbird::plugin::storage;
use sunbird::plugin::stores::{Cell, sql};
use sunbird::plugin::types::{Icon, Place, Platform};
use sunbird::plugin::ui::{
    Action, Choice, Decorator, MenuTarget, MessageAction, Piece, Rendered, UiError,
    add_menu_action, add_message_action, choose, copy, current_place, decorate, toast,
};
use sunbird_sdk::{Api, Decoration, Event};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::times!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hook {
    History,
    Deleted,
    Create,
    Update,
    Delete,
    Bulk,
    Ready,
    MessagesGet,
    DeleteConfirm,
    Restore,
    Names,
    ClearHistory,
    RemoveDeleted,
    BarHistory,
    BarDeleted,
    ClearLogged,
    DirectChats,
    Edits,
    Versions,
    Bare,
    Gray,
    Look,
    Highlight,
    Fold,
    Fill,
    Attribute,
    Save,
    Mutes,
    Ignore,
    Unignore,
    OpenLog,
    LogMenu,
    Sort,
    ClearVisible,
    Window,
    Tabs,
    Search,
    More,
    ClearLog,
    Ghost,
    Pick(Tab),
    DeletedAt,
    Bind,
    BringBack,
    LookAgain,
    CopyText(u32),
    MoreOf(u32),
    Forget(u32),
    Jump(u32),
    Profile(u32),
    Version(u32),
    SaveFile,
    ReadFile,
}

const FIXED: [Hook; 50] = [
    Hook::History,
    Hook::Deleted,
    Hook::Create,
    Hook::Update,
    Hook::Delete,
    Hook::Bulk,
    Hook::Ready,
    Hook::MessagesGet,
    Hook::DeleteConfirm,
    Hook::Restore,
    Hook::Names,
    Hook::ClearHistory,
    Hook::RemoveDeleted,
    Hook::BarHistory,
    Hook::BarDeleted,
    Hook::ClearLogged,
    Hook::DirectChats,
    Hook::Edits,
    Hook::Versions,
    Hook::Bare,
    Hook::Gray,
    Hook::Look,
    Hook::Highlight,
    Hook::Fold,
    Hook::Fill,
    Hook::Attribute,
    Hook::Save,
    Hook::Mutes,
    Hook::Ignore,
    Hook::Unignore,
    Hook::OpenLog,
    Hook::LogMenu,
    Hook::Sort,
    Hook::ClearVisible,
    Hook::Window,
    Hook::Tabs,
    Hook::Search,
    Hook::More,
    Hook::ClearLog,
    Hook::Ghost,
    Hook::Pick(Tab::All),
    Hook::Pick(Tab::Deleted),
    Hook::Pick(Tab::Edited),
    Hook::Pick(Tab::GhostPings),
    Hook::DeletedAt,
    Hook::Bind,
    Hook::BringBack,
    Hook::LookAgain,
    Hook::SaveFile,
    Hook::ReadFile,
];
const VERSION_TAGS: u32 = 1 << 15;
const ROW_TAGS: u32 = 1 << 16;
const ROW_BUTTONS: u32 = 5;

impl From<Hook> for u32 {
    fn from(hook: Hook) -> Self {
        let row = |row: Self, button: Self| {
            ROW_TAGS
                .saturating_add(row.saturating_mul(ROW_BUTTONS))
                .saturating_add(button)
        };
        match hook {
            Hook::CopyText(index) => row(index, 0),
            Hook::MoreOf(index) => row(index, 1),
            Hook::Forget(index) => row(index, 2),
            Hook::Jump(index) => row(index, 3),
            Hook::Profile(index) => row(index, 4),
            Hook::Version(index) => VERSION_TAGS.saturating_add(index).min(ROW_TAGS - 1),
            fixed => (0..)
                .zip(FIXED)
                .find_map(|(tag, known)| (known == fixed).then_some(tag))
                .unwrap_or(Self::MAX),
        }
    }
}

impl TryFrom<u32> for Hook {
    type Error = u32;

    fn try_from(tag: u32) -> Result<Self, u32> {
        if let Some(row) = tag.checked_sub(ROW_TAGS) {
            let index = row / ROW_BUTTONS;
            return Ok(match row % ROW_BUTTONS {
                0 => Self::CopyText(index),
                1 => Self::MoreOf(index),
                2 => Self::Forget(index),
                3 => Self::Jump(index),
                _ => Self::Profile(index),
            });
        }
        if let Some(index) = tag.checked_sub(VERSION_TAGS) {
            return Ok(Self::Version(index));
        }
        usize::try_from(tag)
            .ok()
            .and_then(|index| FIXED.get(index).copied())
            .ok_or(tag)
    }
}

const RED: u32 = 0xFFF2_3F43;
const MUTED_RED: u32 = 0xB3F2_3F43;
const LIMIT: usize = 8192;
const CHANGES_LIMIT: usize = 50;
const RESTORE_DELAY_MS: u32 = 300;
const LOOK_AGAIN_MS: u32 = 2_000;
const LOOKS: u32 = 6;
const LOAD_SLICE: usize = 32;
const PAGE_SLICE: usize = 8;
const SAVE_SLICE: usize = 100;
const SAVED_SLACK: usize = 65_536;
const SLOW_SAVE_MS: u64 = 1_000;
const LOAD_WAIT_MS: u32 = 20;
const SAVED: &str = "history:";
const HELD: &str = "held";
const IGNORED: &str = "ignored:";
const SAVED_CAPS: Caps = Caps {
    rows: CAPS.rows,
    bytes: CAPS.bytes - 1,
};
const DAY: u64 = 86_400_000;
const NAMES_LIMIT: usize = 4096;
const KNOWN_LIMIT: usize = 2048;
const MARKUP: &str = "message-content-markup";
const AFTER_TIME: &str = "message-time";
const TOOLBAR: &str = "message-toolbar";
const MEDIA: &str = "message-media";

const KEEP_DELETED: &str = "keepDeleted";
const KEEP_EDITS: &str = "keepEdits";
const KEEP_ATTACHMENTS: &str = "keepAttachments";
const IGNORE_BOTS: &str = "ignoreBots";
const IGNORE_SELF: &str = "ignoreSelf";
const IGNORE_USERS: &str = "ignoreUsers";
const IGNORE_CHANNELS: &str = "ignoreChannels";
const IGNORE_GUILDS: &str = "ignoreGuilds";
const IGNORE_MUTED: &str = "ignoreMuted";
const KEEP_ACROSS_RESTARTS: &str = "keepAcrossRestarts";
const DAYS_TO_KEEP: &str = "daysToKeep";
const EXPORT_LOG: &str = "exportLog";
const CLEAR_SAVED: &str = "clearSaved";
const SAVE_LOG: &str = "saveLog";
const READ_LOG: &str = "readLog";
const NOTIFY_GHOST_PINGS: &str = "notifyGhostPings";
const DAYS_DEFAULT: f64 = 30.0;
const SORT_NEWEST: &str = "sortNewest";
const SHOW_BUTTON: &str = "showLogsButton";
const PER_PAGE: &str = "logsPerPage";
const IGNORE_WEBHOOKS: &str = "ignoreWebhooks";
const ALWAYS_DMS: &str = "alwaysLogDirectMessages";
const ALWAYS_CURRENT: &str = "alwaysLogCurrentChannel";
const ALWAYS_LOG: &str = "whitelistedIds";
const NEVER_LOG: &str = "blacklistedIds";
const MUTES_SETTLE_MS: u32 = 2_000;
const USER_GUILD_SETTINGS_UPDATE: &str = "USER_GUILD_SETTINGS_UPDATE";

const MUTED_SERVERS: &str = "SELECT k FROM user_guild_settings WHERE json_extract(CAST(v AS TEXT), '$.muted') = 1 AND coalesce(json_extract(CAST(v AS TEXT), '$.mute_config.end_time'), '9') > strftime('%Y-%m-%dT%H:%M:%S', 'now')";
const MUTED_CHANNELS: &str = "SELECT json_extract(o.value, '$.channel_id') FROM user_guild_settings g, json_each(CAST(g.v AS TEXT), '$.channel_overrides') o WHERE json_extract(o.value, '$.muted') = 1 AND coalesce(json_extract(o.value, '$.mute_config.end_time'), '9') > strftime('%Y-%m-%dT%H:%M:%S', 'now')";
const UNDER: &str = "WITH RECURSIVE room(id, parent) AS MATERIALIZED (SELECT json_extract(CAST(v AS TEXT), '$.id'), json_extract(CAST(v AS TEXT), '$.parent_id') FROM channels), under(id) AS (SELECT value FROM json_each(?) UNION SELECT room.id FROM room JOIN under ON room.parent = under.id) SELECT id FROM under";

const SWITCHES: [(&str, &str, &str, bool); 14] = [
    (KEEP_DELETED, "Keep deleted messages", "Shown in red", true),
    (
        KEEP_EDITS,
        "Keep edit history",
        "Earlier versions show under the message",
        true,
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
        IGNORE_MUTED,
        "Ignore muted channels",
        "Servers, categories and channels you muted are not kept, nor their threads",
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

const UNUSED_FIELDS: [&str; 9] = [
    "member",
    "reactions",
    "interaction",
    "interaction_metadata",
    "resolved",
    "thread",
    "application",
    "activity",
    "call",
];

const BODY_FIELDS: [&str; 8] = [
    "content",
    "attachments",
    "embeds",
    "sticker_items",
    "stickers",
    "components",
    "poll",
    "message_snapshots",
];
const QUOTED_CARDS: [&str; 3] = ["embeds", "components", "message_snapshots"];
const CHAT_TYPES: [u64; 4] = [0, 19, 20, 23];
const LOADING: u64 = 1 << 7;
const SILENT: u64 = 1 << 12;
const NOT_KEPT: &str = "Content not kept";
const VOUCHES: &str = "plumecord:vouches";

const UNUSED_AUTHOR_FIELDS: [&str; 5] = [
    "avatar_decoration_data",
    "collectibles",
    "clan",
    "primary_guild",
    "display_name_styles",
];

fn spec(key: &str, title: &str, description: Option<&str>, kind: Kind) -> Spec {
    Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: description.map(str::to_owned),
        kind,
    }
}

fn switch_spec(&(key, title, description, default): &(&str, &str, &str, bool)) -> Spec {
    spec(
        key,
        title,
        Some(description),
        Kind::Switch(SwitchSpec {
            default,
            holds: None,
        }),
    )
}

fn settings_page() -> Vec<Spec> {
    let mut specs = vec![switch_spec(&SWITCHES[0]), looks::style_spec()];
    specs.push(switch_spec(&SWITCHES[8]));
    specs.extend(SWITCHES[1..6].iter().map(switch_spec));
    specs.extend(LISTS.iter().map(|&(key, title, description)| {
        spec(key, title, Some(description), Kind::Text(String::new()))
    }));
    specs.push(switch_spec(&SWITCHES[6]));
    specs.push(spec(
        DAYS_TO_KEEP,
        "Days to keep saved history",
        Some("0 keeps it until the space for it is full"),
        Kind::Number(DAYS_DEFAULT),
    ));
    specs.extend(SWITCHES[9..11].iter().map(switch_spec));
    specs.push(spec(
        PER_PAGE,
        "Messages per page",
        Some("How many the log window shows at once"),
        Kind::Number(50.0),
    ));
    specs.push(switch_spec(&SWITCHES[7]));
    specs.extend(SWITCHES[11..].iter().map(switch_spec));
    specs.extend(
        [
            (
                ALWAYS_LOG,
                "Always logged",
                "IDs kept even with Ignore bots or Ignore muted channels on",
            ),
            (
                NEVER_LOG,
                "Never logged",
                "User, channel or server IDs. Adds to the Ignored lists",
            ),
        ]
        .map(|(key, title, description)| {
            spec(key, title, Some(description), Kind::Text(String::new()))
        }),
    );
    specs.push(spec(
        EXPORT_LOG,
        "Copy log as JSON",
        Some("Everything kept for this account, to your clipboard"),
        Kind::Button(None),
    ));
    specs.push(spec(
        SAVE_LOG,
        "Save log to a file",
        Some("Everything kept for this account, where you choose"),
        Kind::Button(None),
    ));
    specs.push(spec(
        READ_LOG,
        "Add a log from a file",
        Some("One saved here or by MessageLoggerEnhanced. What is already kept stays"),
        Kind::Button(None),
    ));
    specs.push(spec(
        CLEAR_SAVED,
        "Clear log",
        Some("Deletes everything kept for this account on this PC"),
        Kind::Button(None),
    ));
    specs
}

fn switch(key: &str) -> bool {
    match settings::get(key) {
        Value::Switch(on) => on,
        _ => SWITCHES
            .iter()
            .any(|&(name, _, _, default)| name == key && default),
    }
}

fn text(key: &str) -> String {
    match settings::get(key) {
        Value::Text(text) => text,
        _ => String::new(),
    }
}

fn menu_ignored(key: &str) -> String {
    storage::get(&format!("{IGNORED}{key}"))
        .as_deref()
        .and_then(String::parse)
        .unwrap_or_default()
}

fn ignore_list(key: &str) -> String {
    format!("{} {}", text(key), menu_ignored(key))
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per switch on the settings page"
)]
struct Options {
    keep_deleted: bool,
    keep_edits: bool,
    keep_attachments: bool,
    ignore_bots: bool,
    ignore_self: bool,
    ignore_muted: bool,
    ignore_users: String,
    ignore_channels: String,
    ignore_guilds: String,
    ignore_webhooks: bool,
    always_log: String,
    never_log: String,
    keep_across_restarts: bool,
    days_to_keep: f64,
}

impl Options {
    fn load() -> Self {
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
            ignore_muted: switch(IGNORE_MUTED),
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

#[derive(Clone, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct AttachmentData {
    id: u64,
    filename: String,
}

#[derive(Clone, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Change {
    text: String,
    removed: bool,
    at: u64,
    #[json(default)]
    since: Option<u64>,
}

#[derive(Clone, Debug, Default)]
struct Entry {
    content: String,
    attachments: Vec<AttachmentData>,
    changes: Vec<Change>,
    deleted_at: Option<u64>,
    channel: Option<u64>,
    guild: Option<u64>,
    author: Option<u64>,
    bot: Option<bool>,
    message: Option<String>,
    owner: Option<u64>,
    ghost: bool,
}

impl Entry {
    fn by_bot(&self) -> bool {
        self.bot == Some(true)
    }
}

#[derive(Clone, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct SavedRow {
    id: u64,
    content: String,
    attachments: Vec<AttachmentData>,
    changes: Vec<Change>,
    deleted_at: Option<u64>,
    channel: Option<u64>,
    guild: Option<u64>,
    author: Option<u64>,
    #[json(default)]
    bot: Option<bool>,
    message: Option<String>,
    #[json(default)]
    owner: Option<u64>,
}

#[derive(Clone, Copy, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct HeldRow {
    id: u64,
    channel: u64,
    guild: Option<u64>,
    #[json(default)]
    owner: Option<u64>,
}

struct Logger {
    _hooks: Vec<Subscription>,
    _interceptors: [Interceptor; 2],
    history: Decorator,
    deleted: Decorator,
    marks: Vec<Decorator>,
    _menu: Vec<Action>,
    _clearing: clearing::Rows,
}

enum Held {
    Logger(Logger),
    Window { _points: window::EntryPoints },
}

#[derive(Default)]
struct Names {
    users: HashMap<u64, String>,
    nicks: HashMap<(u64, u64), String>,
    channels: HashMap<u64, String>,
    roles: HashMap<u64, String>,
    asked: HashSet<(u64, markup::Mention)>,
}

impl Names {
    fn len(&self) -> usize {
        self.users.len() + self.nicks.len() + self.channels.len() + self.roles.len()
    }
}

struct InGuild<'a> {
    names: &'a Names,
    guild: Option<u64>,
}

impl markup::Names for InGuild<'_> {
    fn user(&self, id: u64) -> Option<&str> {
        self.guild
            .and_then(|guild| self.names.nicks.get(&(guild, id)))
            .or_else(|| self.names.users.get(&id))
            .map(String::as_str)
    }

    fn channel(&self, id: u64) -> Option<&str> {
        self.names.channels.get(&id).map(String::as_str)
    }

    fn role(&self, id: u64) -> Option<&str> {
        self.names.roles.get(&id).map(String::as_str)
    }

    fn time(&self, seconds: i64, style: u8) -> String {
        times::shown(seconds, times::TimeStyle::Written(style))
    }
}

#[derive(Default)]
struct State {
    seen: HashMap<u64, Entry>,
    skipped: HashSet<u64>,
    account: Option<u64>,
    loaded: Option<u64>,
    loading: bool,
    held: HashMap<u64, HeldRow>,
    gone: HashSet<u64>,
    dropped: HashSet<u64>,
    unresolved: HashMap<u64, u32>,
}

impl State {
    fn sign_in(&mut self, account: u64) {
        if self.account.replace(account).is_none() && Options::load().ignore_self {
            self.seen.retain(|_, entry| {
                entry.author != Some(account) || entry.owner.is_some() || entry.deleted_at.is_some()
            });
        }
    }

    fn skip(&mut self, id: u64) {
        if self.skipped.len() >= LIMIT {
            self.skipped.clear();
        }
        self.skipped.insert(id);
    }

    fn slot(&mut self, id: u64) -> &mut Entry {
        if !self.seen.contains_key(&id) && self.seen.len() >= LIMIT {
            self.evict();
        }
        self.seen.entry(id).or_default()
    }

    fn hold(&mut self, id: u64, channel: Option<u64>, guild: Option<u64>, owner: Option<u64>) {
        if let Some(channel) = channel {
            self.held.entry(id).or_insert(HeldRow {
                id,
                channel,
                guild,
                owner,
            });
        }
    }

    fn evict(&mut self) {
        let mut ids = self
            .seen
            .iter()
            .map(|(id, entry)| (has_history(entry), !entry.by_bot(), *id))
            .collect::<Vec<_>>();
        ids.sort_unstable();
        for (.., id) in ids.into_iter().take(LIMIT / 8) {
            self.seen.remove(&id);
        }
    }
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static STATE: RefCell<State> = RefCell::new(State::default());
    static NAMES: RefCell<Names> = RefCell::new(Names::default());
    static KNOWN: RefCell<AccountScope<HashMap<u64, bool>>> = const { RefCell::new(AccountScope::new()) };
    static MUTED: RefCell<AccountScope<HashSet<u64>>> = const { RefCell::new(AccountScope::new()) };
    static LEFT_OUT: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static HOST_MARKUP: Flag<bool> = const { Flag::new(false) };
    static DIRTY: Flag<bool> = const { Flag::new(false) };
    static ARMED: Flag<bool> = const { Flag::new(false) };
    static LOOKING: Flag<bool> = const { Flag::new(false) };
    static SAVE: Flag<u64> = const { Flag::new(0) };
    static LAST_SAVE: Flag<u64> = const { Flag::new(0) };
    static SAVED_LEN: Flag<usize> = const { Flag::new(0) };
}

fn with_held(work: impl FnOnce(&Logger)) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Logger(held)) = switchboard.held(Toggle::MessageLogger) {
            work(held);
        }
    });
}

fn window_on() -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::MessageLoggerEnhanced))
}

fn redraw_history(id: Option<u64>) {
    with_held(|held| held.history.invalidate(id));
}

fn redraw_deleted(id: Option<u64>) {
    with_held(|held| {
        held.deleted.invalidate(id);
        for mark in &held.marks {
            mark.invalidate(id);
        }
        looks::redraw(id);
    });
}

fn redraw(id: Option<u64>) {
    redraw_history(id);
    redraw_deleted(id);
}

fn menu_row(label: &str, icon: Option<&str>, danger: bool) -> MessageAction {
    MessageAction {
        row: Choice {
            label: label.to_owned(),
            icon: icon.map(|name| Icon::Mana(name.to_owned())),
            danger,
        },
        priority: 0,
        conditional: true,
        children: Vec::new(),
    }
}

fn add_menu_row(tag: Hook, label: &str, icon: Option<&str>, danger: bool) -> Option<Action> {
    add_message_action(tag.into(), &menu_row(label, icon, danger))
        .inspect_err(|err| {
            write(
                Level::Warn,
                &format!("message menu is unavailable ({err:?})"),
            );
        })
        .ok()
}

fn add_ignore_rows() -> Vec<Action> {
    let mut rows = Vec::new();
    for target in [MenuTarget::User, MenuTarget::Channel, MenuTarget::Guild] {
        for (tag, label, icon) in [
            (Hook::Unignore, "Stop ignoring in Message Logger", "Eye"),
            (Hook::Ignore, "Ignore in Message Logger", "EyeSlash"),
        ] {
            match add_menu_action(tag.into(), target, &menu_row(label, Some(icon), false)) {
                Ok(row) => rows.push(row),
                Err(UiError::NotOnThisPlatform) => {}
                Err(err) => write(Level::Warn, &format!("{label} is unavailable ({err:?})")),
            }
        }
    }
    rows
}

const fn list_key(target: MenuTarget) -> &'static str {
    match target {
        MenuTarget::User => IGNORE_USERS,
        MenuTarget::Channel => IGNORE_CHANNELS,
        MenuTarget::Guild => IGNORE_GUILDS,
    }
}

fn ignore_shown(tag: Hook, target: MenuTarget, id: u64) -> bool {
    if window_on() {
        return false;
    }
    let key = list_key(target);
    match tag {
        Hook::Ignore => !excluded_id(&ignore_list(key), Some(id)),
        Hook::Unignore => excluded_id(&menu_ignored(key), Some(id)),
        _ => false,
    }
}

async fn toggle_listed(key: &str, id: u64) {
    let list = toggled(&menu_ignored(key), id);
    if let Err(err) = storage::set(&format!("{IGNORED}{key}"), &list.to_json()) {
        write(Level::Warn, &format!("saving the ignore list: {err:?}"));
        toast("Couldn't save the ignore list");
        return;
    }
    redraw(None);
    save().await;
}

fn hooks() -> Result<Logger, String> {
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let mut hooks = vec![subscribe(Hook::Ready.into(), Event::Ready.name(), all)?];
    for (tag, event) in [
        (Hook::Create, Event::MessageCreate),
        (Hook::Update, Event::MessageUpdate),
        (Hook::Delete, Event::MessageDelete),
        (Hook::Bulk, Event::MessageDeleteBulk),
    ] {
        hooks.push(subscribe(tag.into(), event.name(), all)?);
    }
    for (tag, event) in [
        (Hook::Delete, Event::MessageDelete),
        (Hook::Bulk, Event::MessageDeleteBulk),
    ] {
        hooks.push(intercept(tag.into(), event.name(), all)?);
    }
    hooks.extend(subscribe(Hook::Mutes.into(), USER_GUILD_SETTINGS_UPDATE, all).ok());
    let (history, deleted) = if let Ok(history) = decorate(Hook::History.into(), MARKUP, 1) {
        HOST_MARKUP.set(true);
        (history, decorate(Hook::Deleted.into(), MARKUP, 1)?)
    } else {
        HOST_MARKUP.set(false);
        let place = Decoration::MessageContent.name();
        (
            decorate(Hook::History.into(), place, 1)?,
            decorate(Hook::Deleted.into(), place, 1)?,
        )
    };
    let marks = marks();
    let clearing = clearing::offer();
    let menu = add_ignore_rows();
    let messages_get = intercept_responses(
        Hook::MessagesGet.into(),
        &Route {
            method: Some(Method::Get),
            endpoint: Api::Messages.into(),
        },
    );
    let delete_confirm = intercept_responses(
        Hook::DeleteConfirm.into(),
        &Route {
            method: Some(Method::Delete),
            endpoint: Endpoint::Path(Pattern {
                prefix: "/channels/".to_owned(),
                suffix: None,
            }),
        },
    );
    Ok(Logger {
        _hooks: hooks,
        _interceptors: [messages_get, delete_confirm],
        history,
        deleted,
        marks,
        _menu: menu,
        _clearing: clearing,
    })
}

fn marks() -> Vec<Decorator> {
    let mut marks = Vec::new();
    let after_name = Decoration::MessageHeader.name();
    marks.extend(
        decorate(Hook::DeletedAt.into(), AFTER_TIME, 1)
            .or_else(|_| decorate(Hook::DeletedAt.into(), after_name, 1))
            .ok(),
    );
    for (tag, place) in [(Hook::Bare, TOOLBAR), (Hook::Gray, MEDIA)] {
        match decorate(tag.into(), place, 1) {
            Ok(mark) => marks.push(mark),
            Err(err) => write(Level::Info, &format!("{place} is unavailable ({err:?})")),
        }
    }
    marks
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::MessageLogger => hooks().map(Held::Logger).map_err(Unavailable),
        Toggle::MessageLoggerEnhanced if !host::wanted(Toggle::MessageLogger) => Err(
            Unavailable::from("Turn on Keep deleted and edited messages first"),
        ),
        Toggle::MessageLoggerEnhanced => window::entry_points()
            .map(|points| Held::Window { _points: points })
            .map_err(Unavailable),
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| {
        if !host::wanted(Toggle::MessageLogger) {
            let _ = switchboard.sync(|_| false, enable);
        }
        switchboard.sync(host::wanted, enable)
    });
    if !window_on() {
        window::close();
    }
    let on = SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::MessageLogger));
    looks::restyle(on);
    looks::fold_soon();
    if reconcile() {
        changed();
    }
    status
}

fn excluded_id(list: &str, id: Option<u64>) -> bool {
    id.is_some_and(|id| parse_ids(list).contains(&id))
}

fn desktop() -> bool {
    matches!(
        running_on(),
        Platform::Windows | Platform::Linux | Platform::Macos
    )
}

fn excluded(
    options: &Options,
    author: Option<u64>,
    channel: Option<u64>,
    guild: Option<u64>,
    bot: Option<bool>,
    kept: bool,
) -> bool {
    let place = [author, channel];
    let never = |id| excluded_id(&options.never_log, id);
    let always = |id| excluded_id(&options.always_log, id);
    if excluded_id(&options.ignore_users, author)
        || excluded_id(&options.ignore_channels, channel)
        || channel.is_some_and(|id| LEFT_OUT.with_borrow(|ids| ids.contains(&id)))
        || place.into_iter().any(never)
    {
        return true;
    }
    if place.into_iter().any(always) {
        return false;
    }
    if excluded_id(&options.ignore_guilds, guild) || never(guild) {
        return true;
    }
    !always(guild)
        && ((options.ignore_bots && bot == Some(true))
            || (options.ignore_muted
                && !always_open(channel, guild, kept)
                && muted(channel, guild)))
}

fn always_open(channel: Option<u64>, guild: Option<u64>, kept: bool) -> bool {
    host::wanted(Toggle::MessageLoggerEnhanced)
        && ((guild.is_none() && switch(ALWAYS_DMS))
            || (switch(ALWAYS_CURRENT)
                && (kept || (channel.is_some() && current_place().channel == channel))))
}

fn muted(channel: Option<u64>, guild: Option<u64>) -> bool {
    MUTED
        .with_borrow_mut(|muted| {
            muted.with_front(host::account(), |_, ids| {
                [channel, guild]
                    .into_iter()
                    .flatten()
                    .any(|id| ids.contains(&id))
            })
        })
        .unwrap_or(false)
}

async fn under(ids: &HashSet<u64>) -> HashSet<u64> {
    if ids.is_empty() {
        return HashSet::new();
    }
    let ids = ids.iter().map(|id| format!("\"{id}\"")).collect::<Vec<_>>();
    rows(UNDER.to_owned(), vec![format!("[{}]", ids.join(","))])
        .await
        .iter()
        .filter_map(|row| cell_text(row.first())?.parse().ok())
        .collect()
}

async fn load_ignored() {
    if !host::wanted(Toggle::MessageLogger) {
        return;
    }
    let listed = Options::load().ignore_channels;
    let found = under(&parse_ids(&listed).into_iter().collect()).await;
    if Options::load().ignore_channels == listed && LEFT_OUT.replace(found.clone()) != found {
        redraw(None);
    }
}

async fn load_muted() {
    if !Options::load().ignore_muted || !host::wanted(Toggle::MessageLogger) {
        return;
    }
    let front = host::account();
    let mut found = HashSet::new();
    for query in [MUTED_SERVERS, MUTED_CHANNELS] {
        found.extend(
            rows(query.to_owned(), Vec::new())
                .await
                .iter()
                .filter_map(|row| cell_text(row.first())?.parse::<u64>().ok()),
        );
    }
    found.extend(under(&found).await);
    if host::account() != front {
        return;
    }
    let _ = MUTED.with_borrow_mut(|muted| muted.with_front(front, |_, ids| *ids = found));
    redraw(None);
}

fn excluded_entry(options: &Options, entry: &Entry, account: Option<u64>) -> bool {
    !shown_to(entry.owner, account)
        || (options.ignore_self && (account.is_none() || entry.author == account))
        || excluded(
            options,
            entry.author,
            entry.channel,
            entry.guild,
            entry.bot,
            true,
        )
}

fn ignored(options: &Options, message: &Message) -> bool {
    let author = message.author();
    message.flags().contains(MessageFlags::EPHEMERAL)
        || (options.ignore_webhooks
            && message
                .json()
                .get("webhook_id")
                .is_some_and(|id| id.kind() != JsonKind::Null))
        || excluded(
            options,
            author.as_ref().and_then(User::id),
            message.channel(),
            message.guild(),
            Some(author.is_some_and(|author| author.bot())),
            false,
        )
}

const fn own(options: &Options, author: Option<u64>, account: Option<u64>) -> bool {
    options.ignore_self
        && match (author, account) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(author), Some(account)) => author == account,
        }
}

async fn channel_key(channel: u64) -> Option<Option<String>> {
    let rows = sql(
        "SELECT k FROM channels WHERE k LIKE ? LIMIT 1".to_owned(),
        vec![format!("%:{channel:020}")],
    )
    .await
    .inspect_err(|err| write(Level::Warn, &format!("reading channel {channel}: {err:?}")))
    .ok()?;
    Some(rows.rows.first().and_then(|row| cell_text(row.first())))
}

async fn channel_guild(channel: u64) -> Option<Option<u64>> {
    let key = channel_key(channel).await??;
    let (guild, _) = key.split_once(':')?;
    let guild = guild.parse().ok()?;
    Some((guild != 0).then_some(guild))
}

fn slim_json(message: &Message, previous: Option<&str>) -> Option<String> {
    let json = message.json();
    let copy = if let Some(copy) = previous.and_then(Json::parse) {
        for (key, value) in json.entries() {
            copy.set(&key, &value.to_text());
        }
        copy
    } else {
        Json::parse(&json.to_text())?
    };
    copy.get("timestamp")?.text()?;
    copy.get("author")?.get("id")?.unsigned()?;
    copy.remove_deep(&unused_fields(), None);
    slim_quoted(&copy);
    Some(copy.to_text())
}

fn slim_quoted(message: &Json) -> bool {
    let Some(quoted) = message.get("referenced_message") else {
        return false;
    };
    let text = quoted.get("content").and_then(|content| content.text());
    if text.is_none_or(|text| text.trim().is_empty()) {
        return false;
    }
    let mut slimmed = false;
    for key in QUOTED_CARDS {
        if quoted
            .get(key)
            .is_some_and(|cards| !cards.items().is_empty())
        {
            quoted.set(key, "[]");
            slimmed = true;
        }
    }
    slimmed
}

fn unused_fields() -> Vec<String> {
    UNUSED_FIELDS
        .iter()
        .chain(&UNUSED_AUTHOR_FIELDS)
        .map(|&key| key.to_owned())
        .collect()
}

fn edited_timestamp(snapshot: &str) -> Option<String> {
    edited_at(&Json::parse(snapshot)?)
}

fn edited_at(message: &Json) -> Option<String> {
    let ts = message.get("edited_timestamp")?.text()?;
    Some(
        ts.strip_suffix('Z')
            .map_or_else(|| ts.clone(), |base| format!("{base}+00:00")),
    )
}

fn attachments_of(message: &Message) -> Vec<AttachmentData> {
    message
        .attachments()
        .iter()
        .filter_map(|attachment| {
            Some(AttachmentData {
                id: attachment.id()?,
                filename: attachment.filename().unwrap_or_default(),
            })
        })
        .collect()
}

fn remember(options: &Options, message: &Message) -> bool {
    let (Some(id), Some(content), Some(snapshot)) =
        (message.id(), message.content(), slim_json(message, None))
    else {
        return false;
    };
    let user = message.author();
    let author = user.as_ref().and_then(User::id);
    STATE.with_borrow_mut(|state| {
        if own(options, author, state.account) {
            return false;
        }
        let entry = state.slot(id);
        if let Some(existing) = entry.message.as_deref()
            && (existing == snapshot || edited_timestamp(existing) > edited_timestamp(&snapshot))
        {
            return false;
        }
        entry.content = content;
        entry.attachments = attachments_of(message);
        entry.channel = message.channel().or(entry.channel);
        entry.guild = message.guild().or(entry.guild);
        entry.author = author.or(entry.author);
        if let Some(user) = user {
            entry.bot = Some(user.bot());
        }
        entry.message = Some(snapshot);
        has_history(entry)
    })
}

fn last_at(deleted_at: Option<u64>, changes: &[Change]) -> u64 {
    changes
        .iter()
        .map(|change| change.at)
        .fold(deleted_at.unwrap_or(0), u64::max)
}

const fn has_history(entry: &Entry) -> bool {
    entry.deleted_at.is_some() || !entry.changes.is_empty()
}

fn mentioned(entry: &Entry, snapshot: Option<&Json>) -> Vec<u64> {
    let mut ids = markup::mentions(&entry.content)
        .into_iter()
        .filter_map(|mention| match mention {
            markup::Mention::User(user) => Some(user),
            _ => None,
        })
        .collect::<Vec<_>>();
    if let Some(snapshot) = snapshot {
        ids.extend(
            snapshot
                .get("mentions")
                .map_or_else(Vec::new, |value| value.items())
                .iter()
                .filter_map(|user| user.get("id")?.unsigned()),
        );
    }
    ids
}

fn is_ghost(entry: &Entry, snapshot: Option<&Json>) -> bool {
    let everyone = snapshot
        .and_then(|message| message.get("mention_everyone")?.boolean())
        .unwrap_or(false);
    let mut pinged = mentioned(entry, snapshot);
    pinged.extend(entry.owner.filter(|_| everyone));
    ghost_ping(
        entry.deleted_at.is_some(),
        &pinged,
        entry.author,
        entry.owner,
    )
}

fn spot_ghost(id: u64) {
    let spotted = STATE.with_borrow_mut(|state| {
        state.seen.get_mut(&id).is_some_and(|entry| {
            let snapshot = entry.message.as_deref().and_then(Json::parse);
            let spotted = !entry.ghost && is_ghost(entry, snapshot.as_ref());
            entry.ghost |= spotted;
            spotted
        })
    });
    if spotted && switch(NOTIFY_GHOST_PINGS) && window_on() {
        defer(Hook::Ghost.into(), id);
    }
}

fn saved_row(id: u64, entry: &Entry) -> SavedRow {
    SavedRow {
        id,
        content: entry.content.clone(),
        attachments: entry.attachments.clone(),
        changes: entry.changes.clone(),
        deleted_at: entry.deleted_at,
        channel: entry.channel,
        guild: entry.guild,
        author: entry.author,
        bot: entry.bot,
        message: entry.message.clone(),
        owner: entry.owner,
    }
}

fn changed() {
    looks::fold_soon();
    DIRTY.set(true);
    if !ARMED.replace(true) {
        defer(Hook::Save.into(), 0);
    }
}

async fn save_later() {
    loop {
        sleep(u32::try_from(SAVE_EVERY_MS).unwrap_or(u32::MAX)).await;
        let started = now();
        if save_due(started, LAST_SAVE.get(), DIRTY.get()) {
            save().await;
            if DIRTY.get() && now().saturating_sub(started) > SLOW_SAVE_MS {
                sleep(u32::try_from(SAVE_EVERY_MS).unwrap_or(u32::MAX)).await;
            }
        }
        if !DIRTY.get() {
            break;
        }
    }
    ARMED.set(false);
}

fn new_save() -> u64 {
    SAVE.set(SAVE.get() + 1);
    SAVE.get()
}

struct Kept {
    count: usize,
    json: String,
    bots: usize,
}

async fn kept_rows(account: u64, options: &Options) -> Kept {
    let cutoff = cutoff(options);
    let mut order = STATE.with_borrow(|state| {
        state
            .seen
            .iter()
            .filter(|(_, entry)| entry.owner == Some(account) && has_history(entry))
            .map(|(id, entry)| {
                (
                    entry.by_bot(),
                    last_at(entry.deleted_at, &entry.changes),
                    *id,
                )
            })
            .filter(|(_, at, _)| *at >= cutoff)
            .collect::<Vec<_>>()
    });
    order.sort_by_key(|(bot, at, _)| (*bot, std::cmp::Reverse(*at)));
    let (people, bots) = order.split_at(order.partition_point(|(bot, ..)| !bot));
    let mut rows = Rows::new(SAVED_CAPS, SAVED_LEN.get() + SAVED_SLACK);
    write_rows(&mut rows, people, account, options).await;
    let from_people = rows.bytes();
    rows.share(SAVED_CAPS.for_bots());
    write_rows(&mut rows, bots, account, options).await;
    let bots = rows.bytes() - from_people;
    let (count, json) = rows.finish();
    SAVED_LEN.set(json.len());
    Kept { count, json, bots }
}

async fn write_rows(rows: &mut Rows, order: &[(bool, u64, u64)], account: u64, options: &Options) {
    for slice in order.chunks(SAVE_SLICE) {
        if rows.full() {
            break;
        }
        sleep(0).await;
        STATE.with_borrow(|state| {
            for (.., id) in slice {
                if let Some(entry) = state.seen.get(id).filter(|entry| {
                    entry.owner == Some(account)
                        && has_history(entry)
                        && !excluded_entry(options, entry, Some(account))
                }) {
                    rows.add(|out| saved_row(*id, entry).write_json(out));
                }
            }
        });
    }
}

async fn save() {
    clearing::learn_chats().await;
    reconcile();
    save_held();
    let Some(account) = current_user() else {
        return;
    };
    DIRTY.set(false);
    LAST_SAVE.set(now());
    bound(account).await;
    let options = Options::load();
    if !options.keep_across_restarts {
        return;
    }
    let key = format!("{SAVED}{account}");
    let save = new_save();
    let Kept { count, json, .. } = kept_rows(account, &options).await;
    if SAVE.get() != save {
        changed();
        return;
    }
    if count == 0 {
        storage::delete(&key);
        return;
    }
    if let Err(err) = storage::set(&key, &json) {
        write(Level::Warn, &format!("saving history: {err:?}"));
    }
}

async fn export_log() {
    let Some(account) = current_user() else {
        toast("Couldn't tell which account is signed in");
        return;
    };
    bound(account).await;
    let Kept { count, json, .. } = kept_rows(account, &Options::load()).await;
    copy(&export(account, now(), &json));
    let ending = if count == 1 { "" } else { "s" };
    toast(&format!("Copied {count} logged message{ending}"));
}

fn erase() {
    new_save();
    for key in storage::keys() {
        if key.starts_with(SAVED) {
            storage::delete(&key);
        }
    }
    storage::delete(VOUCHES);
}

fn keep_vouches() {
    if let Err(err) = storage::set(VOUCHES, "true") {
        write(Level::Warn, &format!("keeping link vouches: {err:?}"));
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the day count is a finite, non-negative whole number first"
)]
fn cutoff(options: &Options) -> u64 {
    let days = if options.days_to_keep.is_finite() {
        options.days_to_keep.max(0.0).floor() as u64
    } else {
        30
    };
    if days > 0 {
        now().saturating_sub(days.saturating_mul(DAY))
    } else {
        0
    }
}

fn restored_row(mut row: SavedRow, account: u64, options: &Options) -> Option<Entry> {
    let owner = read_back(row.owner, account)?;
    if !row.changes.iter().all(|change| change.at > 0) {
        return None;
    }
    let snapshot = row.message.as_deref().and_then(Json::parse);
    if let Some(snapshot) = snapshot.as_ref().filter(|snapshot| slim_quoted(snapshot)) {
        row.message = Some(snapshot.to_text());
    }
    let bot = row.bot.or_else(|| {
        let author = snapshot.as_ref()?.get("author")?;
        author.get("id")?.unsigned()?;
        Some(
            author
                .get("bot")
                .and_then(|flag| flag.boolean())
                .unwrap_or(false),
        )
    });
    if excluded(options, row.author, row.channel, row.guild, bot, true) {
        return None;
    }
    let message = row.message.filter(|_| {
        row.author.is_some()
            && snapshot.is_some_and(|value| {
                value.get("id").and_then(|id| id.unsigned()) == Some(row.id)
                    && value
                        .get("timestamp")
                        .and_then(|value| value.text())
                        .is_some()
                    && value
                        .get("author")
                        .and_then(|author| author.get("id"))
                        .and_then(|id| id.unsigned())
                        == row.author
            })
    });
    let mut changes = row.changes;
    changes.drain(..changes.len().saturating_sub(CHANGES_LIMIT));
    for change in &mut changes {
        change.text = clipped(&change.text).to_owned();
    }
    let mut entry = Entry {
        content: row.content,
        attachments: row.attachments,
        changes,
        deleted_at: row.deleted_at,
        channel: row.channel,
        guild: row.guild,
        author: row.author,
        bot,
        message,
        owner: Some(owner),
        ghost: false,
    };
    let snapshot = entry.message.as_deref().and_then(Json::parse);
    entry.ghost = is_ghost(&entry, snapshot.as_ref());
    Some(entry)
}

fn merge(existing: &mut Entry, saved: Entry) {
    if !shown_to(existing.owner, saved.owner) {
        return;
    }
    existing.owner = saved.owner;
    let mut changes = saved.changes;
    changes.append(&mut existing.changes);
    changes.sort_by_key(|change| change.at);
    changes.dedup_by(|a, b| a.at == b.at && a.removed == b.removed && a.text == b.text);
    changes.drain(..changes.len().saturating_sub(CHANGES_LIMIT));
    existing.changes = changes;
    existing.deleted_at = existing.deleted_at.or(saved.deleted_at);
    existing.channel = existing.channel.or(saved.channel);
    existing.guild = existing.guild.or(saved.guild);
    existing.author = existing.author.or(saved.author);
    existing.bot = existing.bot.or(saved.bot);
    existing.ghost |= saved.ghost;
    if existing.message.is_none() {
        existing.content = saved.content;
        existing.attachments = saved.attachments;
        existing.message = saved.message;
    }
}

fn bind(id: Option<u64>) {
    let start = STATE.with_borrow_mut(|state| {
        if let Some(id) = id {
            state.sign_in(id);
        }
        !state.loading && owed(state.loaded, state.account).is_some()
    });
    if start {
        defer(Hook::Bind.into(), 0);
    }
}

async fn bound(account: u64) {
    STATE.with_borrow_mut(|state| state.sign_in(account));
    load_history().await;
    while STATE.with_borrow(|state| state.loading) {
        sleep(LOAD_WAIT_MS).await;
    }
}

async fn load_history() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.loading, true)) {
        return;
    }
    let mut loaded = false;
    while let Some(id) = STATE.with_borrow_mut(|state| {
        let owed = owed(state.loaded, state.account)?;
        state.loaded = Some(owed);
        Some(owed)
    }) {
        loaded |= load_saved(id).await;
    }
    STATE.with_borrow_mut(|state| state.loading = false);
    if reconcile() {
        changed();
    }
    clearing::learn_chats().await;
    if loaded {
        redraw(None);
        window::refresh().await;
    }
}

async fn load_saved(id: u64) -> bool {
    let options = Options::load();
    if !options.keep_across_restarts {
        return false;
    }
    let Some(text) = storage::get(&format!("{SAVED}{id}")) else {
        return false;
    };
    SAVED_LEN.set(text.len());
    let mut items = elements(&text);
    let mut rows = Vec::new();
    let mut sizes = Vec::new();
    loop {
        sleep(0).await;
        let slice = items.by_ref().take(LOAD_SLICE).collect::<Vec<_>>();
        if slice.is_empty() {
            break;
        }
        for item in slice {
            if let Some(row) = Json::parse(item).and_then(SavedRow::from_json) {
                sizes.push(Size {
                    at: last_at(row.deleted_at, &row.changes),
                    bytes: item.len() + 1,
                    bot: row.bot == Some(true),
                });
                rows.push(row);
            }
        }
    }
    drop(items);
    drop(text);
    let kept = keep(&sizes, &SAVED_CAPS, cutoff(&options))
        .into_iter()
        .collect::<HashSet<_>>();
    let mut rows = rows
        .into_iter()
        .enumerate()
        .filter(|(index, _)| kept.contains(index))
        .map(|(_, row)| row);
    loop {
        sleep(0).await;
        let slice = rows.by_ref().take(LOAD_SLICE).collect::<Vec<_>>();
        if slice.is_empty() {
            return true;
        }
        let entries = slice
            .into_iter()
            .filter_map(|row| Some((row.id, restored_row(row, id, &options)?)))
            .collect::<Vec<_>>();
        STATE.with_borrow_mut(|state| {
            for (row_id, entry) in entries {
                match state.seen.get_mut(&row_id) {
                    Some(existing) => merge(existing, entry),
                    None => {
                        state.seen.insert(row_id, entry);
                    }
                }
            }
        });
    }
}

fn read_account() {
    bind(current_user());
}

fn ensure_account() {
    if STATE.with_borrow(|state| state.account.is_some()) {
        return;
    }
    if let Some(user) = current_user() {
        bind(Some(user));
    }
}

fn clock(at: u64) -> String {
    times::shown_ms(at, times::TimeStyle::Clock)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\*_~|`<>[]#-:@".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn after(text: &str, note: &str) -> String {
    let last = text.lines().last().unwrap_or_default().trim();
    if last.starts_with('#') || last.starts_with("-# ") || last.ends_with("```") {
        format!("{text}\n{note}")
    } else {
        format!("{text} {note}")
    }
}

fn history_markup(entry: &Entry) -> String {
    entry
        .changes
        .iter()
        .map(|change| {
            let at = change.at / 1000;
            if change.removed {
                format!("Removed {} · <t:{at}:t>", escape(&change.text))
            } else if change.text.trim().is_empty() {
                format!("(empty) (edited <t:{at}:t>)")
            } else {
                after(&change.text, &format!("(edited <t:{at}:t>)"))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn history_text(entry: &Entry, names: &impl markup::Names) -> String {
    let at = now();
    entry
        .changes
        .iter()
        .map(|change| {
            if change.removed {
                format!("Removed {} · {}", change.text, clock(change.at))
            } else {
                let text = markup::plain(&change.text, names, at);
                let shown = if text.trim().is_empty() {
                    "(empty)"
                } else {
                    &text
                };
                format!("{shown} (edited {})", clock(change.at))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn mark_deleted(options: &Options, id: u64, channel: Option<u64>, guild: Option<u64>) -> bool {
    let marked = STATE.with_borrow_mut(|state| {
        if state.skipped.contains(&id) {
            return None;
        }
        let (author, bot, channel, guild, copy) =
            state
                .seen
                .get(&id)
                .map_or((None, None, channel, guild, false), |entry| {
                    (
                        entry.author,
                        entry.bot,
                        channel.or(entry.channel),
                        guild.or(entry.guild),
                        entry.message.is_some() && entry.author.is_some(),
                    )
                });
        let skipped = if copy {
            own(options, author, state.account)
                || excluded(options, author, channel, guild, bot, false)
        } else {
            excluded(options, None, channel, guild, None, false)
        };
        if skipped {
            return None;
        }
        let copy = copy && state.account.is_some();
        let entry = state.slot(id);
        entry.channel = channel;
        entry.guild = guild;
        entry.deleted_at.get_or_insert_with(now);
        let marked = (!entry.changes.is_empty(), copy, entry.owner.is_none());
        let owner = entry.owner;
        state.hold(id, channel, guild, owner);
        Some(marked)
    });
    let Some((history, copy, unowned)) = marked else {
        return false;
    };
    redraw_deleted(Some(id));
    if history {
        redraw_history(Some(id));
    }
    spot_ghost(id);
    if !copy {
        defer(Hook::Fill.into(), id);
    }
    if unowned {
        defer(Hook::Attribute.into(), id);
    }
    true
}

async fn cached(id: u64, channel: Option<u64>) -> Result<Option<Entry>, String> {
    let mut lookups = Vec::new();
    if let Some(channel) = channel {
        lookups.push((
            "SELECT CAST(v AS TEXT) FROM messages WHERE k = ? LIMIT 1",
            format!("{channel:020}:{id:020}"),
        ));
    }
    lookups.push((
        "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1",
        format!("%{id:020}"),
    ));
    for (query, key) in lookups {
        let rows = sql(query.to_owned(), vec![key])
            .await
            .inspect_err(|err| write(Level::Warn, &format!("reading message {id}: {err:?}")))?;
        if let Some(entry) = rows
            .rows
            .first()
            .and_then(|row| cell_text(row.first()))
            .and_then(|text| entry_from_json(id, &text))
        {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}

fn entry_from_json(id: u64, text: &str) -> Option<Entry> {
    let copy = Json::parse(text)?;
    if copy.get("id")?.unsigned()? != id {
        return None;
    }
    copy.get("timestamp")?.text()?;
    let author = copy.get("author")?;
    let attachments = copy
        .get("attachments")
        .map_or_else(Vec::new, |value| value.items())
        .iter()
        .filter_map(|attachment| {
            Some(AttachmentData {
                id: attachment.get("id")?.unsigned()?,
                filename: attachment
                    .get("filename")
                    .and_then(|name| name.text())
                    .unwrap_or_default(),
            })
        })
        .collect();
    let entry = Entry {
        content: copy
            .get("content")
            .and_then(|content| content.text())
            .unwrap_or_default(),
        attachments,
        changes: Vec::new(),
        deleted_at: None,
        channel: copy.get("channel_id").and_then(|id| id.unsigned()),
        guild: copy.get("guild_id").and_then(|id| id.unsigned()),
        author: Some(author.get("id")?.unsigned()?),
        bot: Some(
            author
                .get("bot")
                .and_then(|bot| bot.boolean())
                .unwrap_or(false),
        ),
        message: None,
        owner: None,
        ghost: false,
    };
    copy.remove_deep(&unused_fields(), None);
    Some(Entry {
        message: Some(copy.to_text()),
        ..entry
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filled {
    Yes,
    Missing,
    Unreadable,
}

async fn fill(id: u64, channel: Option<u64>) -> Filled {
    if STATE.with_borrow(|state| {
        state
            .seen
            .get(&id)
            .is_some_and(|entry| entry.message.is_some())
    }) {
        return Filled::Yes;
    }
    let found = match cached(id, channel).await {
        Ok(Some(found)) => found,
        Ok(None) => return Filled::Missing,
        Err(_) => return Filled::Unreadable,
    };
    STATE.with_borrow_mut(|state| {
        let entry = state.slot(id);
        if entry.message.is_some() {
            return;
        }
        entry.content = found.content;
        entry.attachments = found.attachments;
        entry.channel = entry.channel.or(found.channel);
        entry.guild = entry.guild.or(found.guild);
        entry.author = found.author;
        entry.bot = found.bot;
        entry.message = found.message;
    });
    Filled::Yes
}

fn look_later(id: u64) {
    let waiting = STATE.with_borrow_mut(|state| {
        let kept = state.seen.get(&id).is_some_and(has_history);
        kept && *state.unresolved.entry(id).or_insert(0) < LOOKS
    });
    if waiting && !LOOKING.replace(true) {
        defer(Hook::LookAgain.into(), 0);
    }
}

fn look_anew() {
    let waiting = STATE.with_borrow_mut(|state| {
        state.unresolved.values_mut().for_each(|looks| *looks = 0);
        !state.unresolved.is_empty()
    });
    if waiting && !LOOKING.replace(true) {
        defer(Hook::LookAgain.into(), 0);
    }
}

async fn look_again() {
    while let Some(looks) = STATE.with_borrow(|state| {
        let looks = state.unresolved.values().copied().min()?;
        (looks < LOOKS).then_some(looks)
    }) {
        sleep(LOOK_AGAIN_MS << looks).await;
        if !host::wanted(Toggle::MessageLogger) {
            STATE.with_borrow_mut(|state| state.unresolved.clear());
            break;
        }
        ensure_account();
        let due = STATE.with_borrow_mut(|state| {
            state
                .unresolved
                .extract_if(|_, looks| *looks < LOOKS)
                .collect::<Vec<_>>()
        });
        for (id, looks) in due {
            fill_deleted(id, true).await;
            attribute_entry(id).await;
            STATE.with_borrow_mut(|state| {
                if let Some(again) = state.unresolved.get_mut(&id) {
                    *again = looks + 1;
                }
            });
        }
    }
    LOOKING.set(false);
}

async fn elsewhere(channel: Option<u64>) -> bool {
    match channel {
        Some(channel) => channel_known(host::account(), channel).await != Some(true),
        None => false,
    }
}

async fn fill_deleted(id: u64, again: bool) {
    let Some(channel) = STATE.with_borrow(|state| {
        state
            .seen
            .get(&id)
            .filter(|entry| entry.deleted_at.is_some())
            .map(|entry| entry.channel)
    }) else {
        return;
    };
    let filled = fill(id, channel).await;
    let options = Options::load();
    let unsure = match filled {
        Filled::Yes => false,
        Filled::Missing => again && elsewhere(channel).await,
        Filled::Unreadable => true,
    };
    if unsure || (options.ignore_self && STATE.with_borrow(|state| state.account.is_none())) {
        look_later(id);
        return;
    }
    let kept = STATE.with_borrow(|state| {
        state.seen.get(&id).is_some_and(|entry| {
            entry.deleted_at.is_some() && !excluded_entry(&options, entry, state.account)
        })
    });
    if !kept || (filled != Filled::Yes && (!desktop() || options.ignore_self)) {
        forget(id);
    } else {
        redraw(Some(id));
        spot_ghost(id);
        if STATE.with_borrow(|state| state.gone.contains(&id)) {
            defer(Hook::BringBack.into(), id);
        }
    }
    changed();
}

fn unmark_deleted(id: u64) {
    let unmarked = STATE.with_borrow_mut(|state| {
        state.held.remove(&id);
        state.gone.remove(&id);
        state.dropped.remove(&id);
        state.seen.get_mut(&id).is_some_and(|entry| {
            entry.ghost = false;
            entry.deleted_at.take().is_some()
        })
    });
    if !unmarked {
        return;
    }
    redraw(Some(id));
    changed();
}

fn take_down(id: u64, channel: Option<u64>, guild: Option<u64>) -> bool {
    let Some(channel) = channel else {
        return false;
    };
    let guild = guild.map_or_else(String::new, |guild| format!(r#","guild_id":"{guild}""#));
    let delete = format!(r#"{{"id":"{id}","channel_id":"{channel}"{guild}}}"#);
    let queued = enqueue(Event::MessageDelete.name(), &delete).is_ok();
    if queued {
        STATE.with_borrow_mut(|state| state.held.remove(&id));
    } else {
        write(Level::Warn, "Couldn't take down a kept message");
    }
    queued
}

fn take_down_all(rows: &[HeldRow]) {
    let mut channels = HashMap::<(u64, Option<u64>), Vec<u64>>::new();
    for row in rows {
        channels
            .entry((row.channel, row.guild))
            .or_default()
            .push(row.id);
    }
    for ((channel, guild), ids) in channels {
        if let [id] = ids[..] {
            take_down(id, Some(channel), guild);
            continue;
        }
        let guild = guild.map_or_else(String::new, |guild| format!(r#","guild_id":"{guild}""#));
        let ids = ids
            .iter()
            .map(|id| format!(r#""{id}""#))
            .collect::<Vec<_>>()
            .join(",");
        let bulk = format!(r#"{{"ids":[{ids}],"channel_id":"{channel}"{guild}}}"#);
        if enqueue(Event::MessageDeleteBulk.name(), &bulk).is_err() {
            write(Level::Warn, "Couldn't take down kept messages");
        }
    }
}

fn reconcile() -> bool {
    let logging = host::wanted(Toggle::MessageLogger) && switch(KEEP_DELETED);
    let rows = STATE.with_borrow_mut(|state| {
        let gone = state
            .held
            .values()
            .filter(|row| {
                let kept = state
                    .seen
                    .get(&row.id)
                    .filter(|entry| entry.deleted_at.is_some());
                released(
                    logging,
                    kept.is_some(),
                    kept.map_or(row.owner, |entry| entry.owner),
                    state.account,
                )
            })
            .copied()
            .collect::<Vec<_>>();
        for row in &gone {
            state.held.remove(&row.id);
        }
        gone
    });
    take_down_all(&rows);
    !rows.is_empty()
}

fn load_held() {
    let rows = storage::get(HELD)
        .as_deref()
        .and_then(Vec::<HeldRow>::parse)
        .unwrap_or_default();
    STATE.with_borrow_mut(|state| {
        for row in rows {
            state.held.entry(row.id).or_insert(row);
        }
    });
}

fn save_held() {
    let rows = STATE.with_borrow(|state| {
        state
            .held
            .values()
            .map(|row| HeldRow {
                owner: state
                    .seen
                    .get(&row.id)
                    .and_then(|entry| entry.owner)
                    .or(row.owner),
                ..*row
            })
            .collect::<Vec<_>>()
    });
    if rows.is_empty() {
        storage::delete(HELD);
    } else if let Err(err) = storage::set(HELD, &rows.to_json()) {
        write(Level::Warn, &format!("saving held deletes: {err:?}"));
    }
}

enum Forgotten {
    Nothing,
    Live,
    Deleted {
        channel: Option<u64>,
        guild: Option<u64>,
    },
}

fn drop_entry(id: u64) -> Forgotten {
    let mut restored = None;
    let forgotten = STATE.with_borrow_mut(|state| {
        state.gone.remove(&id);
        state.dropped.remove(&id);
        state.unresolved.remove(&id);
        let Some(entry) = state.seen.get_mut(&id).filter(|entry| has_history(entry)) else {
            return Forgotten::Nothing;
        };
        if entry.deleted_at.is_none() {
            if entry.changes.iter().any(|change| change.removed) {
                restored = entry
                    .channel
                    .zip(entry.message.as_deref().and_then(Json::parse))
                    .map(|(channel, message)| (channel, entry.guild, message));
            }
            entry.changes.clear();
            return Forgotten::Live;
        }
        let (channel, guild) = (entry.channel, entry.guild);
        state.seen.remove(&id);
        Forgotten::Deleted { channel, guild }
    });
    if let Some((channel, guild, message)) = restored {
        put_back(id, channel, guild, &with_removed(&message, None, &[]));
    }
    forgotten
}

fn forget(id: u64) -> Forgotten {
    let forgotten = drop_entry(id);
    if !matches!(forgotten, Forgotten::Nothing) {
        new_save();
    }
    match forgotten {
        Forgotten::Nothing => {}
        Forgotten::Live => redraw(Some(id)),
        Forgotten::Deleted { channel, guild } => {
            if !take_down(id, channel, guild) {
                redraw(Some(id));
            }
        }
    }
    forgotten
}

fn logged(id: u64) -> bool {
    ensure_account();
    let options = Options::load();
    STATE.with_borrow(|state| {
        state.seen.get(&id).is_some_and(|entry| {
            has_history(entry) && !excluded_entry(&options, entry, state.account)
        })
    })
}

fn remove(id: u64) {
    if !matches!(forget(id), Forgotten::Nothing) {
        changed();
    }
}

async fn clear_saved() {
    let Some(account) = current_user() else {
        toast("Couldn't tell which account is signed in");
        return;
    };
    bound(account).await;
    let ids = STATE.with_borrow(|state| {
        state
            .seen
            .iter()
            .filter(|(_, entry)| has_history(entry) && shown_to(entry.owner, Some(account)))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
    });
    for id in ids {
        forget(id);
    }
    new_save();
    storage::delete(&format!("{SAVED}{account}"));
    storage::delete(&format!("{VOUCHES}:{account}"));
}

async fn confirm_clear() {
    let options = vec![
        Choice {
            label: "Clear".to_owned(),
            icon: None,
            danger: true,
        },
        Choice {
            label: "Cancel".to_owned(),
            icon: None,
            danger: false,
        },
    ];
    let picked = choose(
        Some("Clear the whole message log?".to_owned()),
        Some(
            "Deletes every message and edit kept for this account, saved ones included".to_owned(),
        ),
        options,
    )
    .await;
    if picked == Some(0) {
        clear_saved().await;
    }
}

fn query_value<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn deleted_in(channel_id: u64, page: &[Json], query: &[(String, String)]) -> Vec<Json> {
    let options = Options::load();
    if !options.keep_deleted {
        return Vec::new();
    }
    let limit = query_value(query, "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(50);
    let full = page.len() >= limit;
    let shown = page
        .iter()
        .filter_map(|message| message.get("id").and_then(|id| id.unsigned()))
        .collect::<HashSet<_>>();
    let oldest = shown.iter().copied().min();
    let newest = shown.iter().copied().max();
    let mut low = if full { oldest } else { None };
    let mut high = None;
    if let Some(after) = query_value(query, "after") {
        if let Ok(after) = after.parse::<u64>() {
            low = Some(after);
            high = if full { newest } else { None };
        }
    } else if let Some(before) = query_value(query, "before") {
        if let Ok(before) = before.parse::<u64>() {
            high = Some(before);
        }
    } else if query_value(query, "around").is_some() {
        low = oldest;
        high = newest;
    }
    STATE.with_borrow_mut(|state| {
        let merged = state
            .seen
            .iter()
            .filter(|&(id, entry)| {
                entry.deleted_at.is_some()
                    && entry.channel == Some(channel_id)
                    && !excluded_entry(&options, entry, state.account)
                    && !shown.contains(id)
                    && low.is_none_or(|low| *id > low)
                    && high.is_none_or(|high| *id < high)
            })
            .filter_map(|(id, entry)| {
                let message = entry.message.as_deref().and_then(Json::parse)?;
                Some((*id, entry.guild, entry.owner, message))
            })
            .collect::<Vec<_>>();
        for &(id, guild, owner, _) in &merged {
            state.hold(id, Some(channel_id), guild, owner);
        }
        merged.into_iter().map(|(.., message)| message).collect()
    })
}

fn newest_first(a: &Json, b: &Json) -> std::cmp::Ordering {
    let id = |message: &Json| message.get("id").and_then(|id| id.unsigned()).unwrap_or(0);
    id(b).cmp(&id(a))
}

fn removed_attachments(old: &Entry, message: &Message) -> Vec<AttachmentData> {
    let kept = message
        .attachments()
        .iter()
        .filter_map(Attachment::id)
        .collect::<HashSet<_>>();
    old.attachments
        .iter()
        .filter(|attachment| !kept.contains(&attachment.id))
        .cloned()
        .collect()
}

fn with_removed(message: &Json, old: Option<&Entry>, removed: &[AttachmentData]) -> Vec<Json> {
    let original = old
        .and_then(|entry| entry.message.as_deref())
        .and_then(Json::parse)
        .and_then(|value| value.get("attachments"))
        .map_or_else(Vec::new, |value| value.items());
    let mut attachments = message
        .get("attachments")
        .map_or_else(Vec::new, |value| value.items());
    attachments.extend(original.into_iter().filter(|attachment| {
        attachment
            .get("id")
            .and_then(|id| id.unsigned())
            .is_some_and(|id| removed.iter().any(|gone| gone.id == id))
    }));
    attachments
}

fn put_back(id: u64, channel: u64, guild: Option<u64>, attachments: &[Json]) {
    let guild = guild.map_or_else(String::new, |guild| format!(r#","guild_id":"{guild}""#));
    let attachments = attachments.to_json();
    let update =
        format!(r#"{{"id":"{id}","channel_id":"{channel}"{guild},"attachments":{attachments}}}"#);
    if enqueue(Event::MessageUpdate.name(), &update).is_err() {
        write(Level::Warn, "Couldn't put removed attachments back");
    }
}

fn take_in(options: &Options, message: &Message) -> bool {
    if !ignored(options, message) {
        return remember(options, message);
    }
    if let Some(id) = message.id() {
        STATE.with_borrow_mut(|state| state.skip(id));
    }
    false
}

fn on_create(payload: &Payload) {
    let Some((message, id)) = payload
        .message()
        .and_then(|message| message.id().map(|id| (message, id)))
    else {
        return;
    };
    let (known, deleted) = STATE.with_borrow(|state| {
        let entry = state.seen.get(&id);
        (
            state.skipped.contains(&id) || entry.is_some_and(|entry| entry.message.is_some()),
            entry.is_some_and(|entry| entry.deleted_at.is_some()),
        )
    });
    if known {
        return;
    }
    let options = Options::load();
    if take_in(&options, &message) {
        if deleted {
            redraw(Some(id));
            spot_ghost(id);
        }
        changed();
    } else if deleted && unwanted(&options, &message) {
        forget(id);
        changed();
    }
}

fn unwanted(options: &Options, message: &Message) -> bool {
    let author = message.author().and_then(|author| author.id());
    ignored(options, message)
        || (options.ignore_self
            && author.is_some()
            && author == STATE.with_borrow(|state| state.account))
}

fn earlier(old: &Entry, changes: &[Change], at: u64) -> Change {
    let since = changes
        .iter()
        .all(|change| change.removed)
        .then(|| edited_timestamp(old.message.as_deref()?))
        .flatten()
        .and_then(|edited| instant(&edited));
    Change {
        text: clipped(&old.content).to_owned(),
        removed: false,
        at,
        since,
    }
}

fn on_update(payload: &Payload) {
    let Some(message) = payload.message() else {
        return;
    };
    let (Some(id), Some(channel), Some(content)) =
        (message.id(), message.channel(), message.content())
    else {
        return;
    };
    let options = Options::load();
    if ignored(&options, &message) {
        return;
    }
    let author = message.author().and_then(|author| author.id());
    let edited = edited_at(&payload.json());
    let Some((old, author)) = STATE.with_borrow(|state| {
        let old = state.seen.get(&id);
        let author = author.or_else(|| old.and_then(|entry| entry.author));
        let newer = old
            .and_then(|entry| entry.message.as_deref())
            .is_some_and(|known| edited_timestamp(known) > edited);
        (!newer && !own(&options, author, state.account)).then(|| (old.cloned(), author))
    }) else {
        return;
    };
    if old.as_ref().is_some_and(|entry| {
        excluded(
            &options,
            entry.author,
            entry.channel,
            entry.guild,
            entry.bot,
            true,
        )
    }) {
        return;
    }
    let at = now();
    let removed = old
        .as_ref()
        .map_or_else(Vec::new, |old| removed_attachments(old, &message));
    let mut changes = old
        .as_ref()
        .map_or_else(Vec::new, |entry| entry.changes.clone());
    let known = changes.len();
    if options.keep_edits
        && let Some(old) = old.as_ref().filter(|old| old.content != content)
    {
        changes.push(earlier(old, &changes, at));
    }
    if !removed.is_empty() && options.keep_attachments {
        let maybe_mine = options.ignore_self && STATE.with_borrow(|state| state.account.is_none());
        if !maybe_mine {
            let attachments = with_removed(&payload.json(), old.as_ref(), &removed);
            put_back(id, channel, message.guild(), &attachments);
        }
        changes.push(Change {
            text: clipped(
                &removed
                    .iter()
                    .map(|attachment| attachment.filename.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
            .to_owned(),
            removed: true,
            at,
            since: None,
        });
    }
    let gained = changes.len() != known;
    if changes.len() > CHANGES_LIMIT {
        changes.drain(..changes.len() - CHANGES_LIMIT);
    }
    let unowned = STATE.with_borrow_mut(|state| {
        let entry = state.slot(id);
        entry.content = content;
        entry.attachments = attachments_of(&message);
        entry.channel = Some(channel);
        entry.guild = message.guild().or(entry.guild);
        entry.author = author;
        if let Some(author) = message.author() {
            entry.bot = Some(entry.bot.unwrap_or(false) || author.bot());
        }
        entry.message = slim_json(&message, entry.message.as_deref());
        entry.changes = changes;
        has_history(entry) && entry.owner.is_none()
    });
    if old.is_some() {
        redraw_history(Some(id));
    }
    if gained {
        if unowned {
            defer(Hook::Attribute.into(), id);
        }
        changed();
    }
}

fn on_delete(payload: &Payload) -> Verdict {
    let Some(id) = payload.id() else {
        return Verdict::Keep;
    };
    let options = Options::load();
    if !options.keep_deleted {
        return Verdict::Keep;
    }
    if mark_deleted(&options, id, payload.channel(), payload.guild()) {
        changed();
        Verdict::Drop
    } else {
        Verdict::Keep
    }
}

fn on_missed_delete(id: u64) {
    STATE.with_borrow_mut(|state| {
        state.gone.insert(id);
        state.dropped.insert(id);
    });
    defer(Hook::BringBack.into(), id);
}

fn mark_bulk(options: &Options, bulk: &Json) -> (Vec<u64>, Vec<u64>) {
    let ids = bulk
        .get("ids")
        .map_or_else(Vec::new, |value| value.items())
        .iter()
        .filter_map(Json::unsigned)
        .collect::<Vec<_>>();
    let channel = bulk.get("channel_id").and_then(|id| id.unsigned());
    let guild = bulk.get("guild_id").and_then(|id| id.unsigned());
    let (marked, remaining): (Vec<u64>, Vec<u64>) = ids
        .into_iter()
        .partition(|&id| mark_deleted(options, id, channel, guild));
    if !marked.is_empty() {
        changed();
    }
    (marked, remaining)
}

fn on_bulk(payload: &Payload) -> Verdict {
    let options = Options::load();
    if !options.keep_deleted {
        return Verdict::Keep;
    }
    let bulk = payload.json();
    let (marked, remaining) = mark_bulk(&options, &bulk);
    if remaining.is_empty() {
        return Verdict::Drop;
    }
    if !marked.is_empty() {
        bulk.set("ids", &remaining.to_json());
        let _ = set_raw_json(payload, &bulk.to_text());
    }
    Verdict::Keep
}

fn channel_of(request: &Request) -> Option<u64> {
    request.channel.or_else(|| {
        request
            .path
            .split('?')
            .next()
            .and_then(|path| path.split('/').nth(2))
            .and_then(|text| text.parse::<u64>().ok())
    })
}

async fn messages_page(request: &Request, status: u16, body: &Body) -> Option<Response> {
    if !(200..300).contains(&status) {
        return None;
    }
    let list = Json::parse(&body.text()?)?;
    if list.kind() != JsonKind::Array {
        return None;
    }
    let options = Options::load();
    let mut refreshed = false;
    for slice in body.messages().chunks(PAGE_SLICE) {
        sleep(0).await;
        for message in slice {
            refreshed |= take_in(&options, message);
        }
    }
    if refreshed {
        changed();
    }
    sleep(0).await;
    if !host::wanted(Toggle::MessageLogger) {
        return None;
    }
    let page = list.items();
    if page.iter().any(|item| {
        item.get("id").and_then(|id| id.unsigned()).is_none()
            || item
                .get("content")
                .and_then(|content| content.text())
                .is_none()
    }) {
        return None;
    }
    let kept = deleted_in(channel_of(request)?, &page, &request.query);
    if kept.is_empty() {
        return None;
    }
    looks::fold();
    let mut merged = page;
    merged.extend(kept);
    merged.sort_by(newest_first);
    Some(Response {
        status,
        body: merged.to_json(),
    })
}

async fn delete_confirmed(request: &Request, status: u16) {
    let options = Options::load();
    if !options.keep_deleted {
        return;
    }
    let path = request.path.split('?').next().unwrap_or("");
    let parts = path.split('/').collect::<Vec<_>>();
    let (Some(channel_id), Some(message_id)) = (
        parts.get(2).and_then(|text| text.parse::<u64>().ok()),
        parts.get(4).and_then(|text| text.parse::<u64>().ok()),
    ) else {
        return;
    };
    if parts.len() != 5 || parts.get(3) != Some(&"messages") {
        return;
    }
    if !(200..300).contains(&status) {
        if status != 404 {
            unmark_deleted(message_id);
        }
        return;
    }
    let kept = STATE.with_borrow(|state| {
        state
            .seen
            .get(&message_id)
            .is_some_and(|entry| entry.deleted_at.is_some())
    });
    if fill(message_id, Some(channel_id)).await != Filled::Yes {
        if kept {
            fill_deleted(message_id, false).await;
        }
        return;
    }
    let Some(message) = STATE.with_borrow(|state| state.seen.get(&message_id).cloned()) else {
        return;
    };
    if message.channel != Some(channel_id) {
        return;
    }
    let guild = if message.guild.is_none() && !options.ignore_guilds.trim().is_empty() {
        let account = STATE.with_borrow(|state| state.account);
        let Some(guild) = channel_guild(channel_id).await else {
            return;
        };
        read_account();
        if STATE.with_borrow(|state| state.account != account) {
            return;
        }
        guild
    } else {
        message.guild
    };
    let options = Options::load();
    if !options.keep_deleted || !mark_deleted(&options, message_id, Some(channel_id), guild) {
        if kept {
            remove(message_id);
        }
        return;
    }
    changed();
    if !kept {
        defer(Hook::Restore.into(), message_id);
    }
}

fn on_missed(tag: Hook, payload: &Payload) {
    if !host::wanted(Toggle::MessageLogger) {
        return;
    }
    ensure_account();
    match tag {
        Hook::Create => on_create(payload),
        Hook::Update => on_update(payload),
        Hook::Delete => {
            if matches!(on_delete(payload), Verdict::Drop)
                && let Some(id) = payload.id()
            {
                on_missed_delete(id);
            }
        }
        Hook::Bulk => {
            let options = Options::load();
            if options.keep_deleted {
                for id in mark_bulk(&options, &payload.json()).0 {
                    on_missed_delete(id);
                }
            }
        }
        _ => {}
    }
}

fn restorable(id: u64) -> Option<Json> {
    let options = Options::load();
    if !options.keep_deleted || !host::wanted(Toggle::MessageLogger) {
        return None;
    }
    STATE
        .with_borrow(|state| {
            let entry = state
                .seen
                .get(&id)
                .filter(|entry| entry.deleted_at.is_some())?;
            (!excluded_entry(&options, entry, state.account))
                .then(|| entry.message.clone())
                .flatten()
        })
        .and_then(|message| Json::parse(&message))
}

async fn restore(id: u64) {
    sleep(RESTORE_DELAY_MS).await;
    if let Some(message) = restorable(id) {
        show_again(&message);
    }
}

async fn bring_back(id: u64) {
    sleep(RESTORE_DELAY_MS).await;
    let Some(message) = restorable(id) else {
        return;
    };
    let gone = STATE.with_borrow_mut(|state| state.gone.remove(&id));
    let channel = message.get("channel_id").and_then(|id| id.unsigned());
    if !gone || channel.is_none() || current_place().channel != channel {
        return;
    }
    let flags = message
        .get("flags")
        .and_then(|flags| flags.unsigned())
        .unwrap_or(0);
    message.set("flags", &(flags | SILENT).to_string());
    show_again(&message);
}

fn show_again(message: &Json) {
    message.set("nonce", "null");
    if enqueue(Event::MessageCreate.name(), &message.to_text()).is_err() {
        write(Level::Warn, "Couldn't restore a deleted message");
    }
}

const fn front_id(account: Account) -> Option<u64> {
    match account {
        Account::Front(user) => Some(user),
        Account::Unknown => None,
    }
}

async fn channel_known(front: Account, channel: u64) -> Option<bool> {
    let cached = KNOWN
        .with_borrow_mut(|known| {
            known.with_front(front, |_, channels| channels.get(&channel).copied())
        })
        .ok()?;
    if cached.is_some() {
        return cached;
    }
    let known = channel_key(channel).await?.is_some();
    if host::account() != front {
        return None;
    }
    KNOWN
        .with_borrow_mut(|scope| {
            scope.with_front(front, |_, channels| {
                if channels.len() >= KNOWN_LIMIT {
                    channels.clear();
                }
                channels.insert(channel, known);
            })
        })
        .ok()?;
    Some(known)
}

async fn channel_read(channel: u64) -> Option<bool> {
    sql(
        "SELECT 1 FROM messages WHERE k >= ? AND k < ? LIMIT 1".to_owned(),
        vec![format!("{channel:020}:"), format!("{channel:020};")],
    )
    .await
    .inspect_err(|err| write(Level::Warn, &format!("reading channel {channel}: {err:?}")))
    .ok()
    .map(|found| !found.rows.is_empty())
}

async fn held(id: u64, channel: u64) -> Option<bool> {
    let held = cached(id, Some(channel)).await.ok()?.is_some();
    if !held && STATE.with_borrow(|state| state.dropped.contains(&id)) {
        return channel_read(channel).await;
    }
    Some(held)
}

async fn attribute_entry(id: u64) {
    let Some(channel) = STATE.with_borrow(|state| {
        state
            .seen
            .get(&id)
            .filter(|entry| entry.owner.is_none() && has_history(entry))
            .map(|entry| entry.channel)
    }) else {
        return;
    };
    let Some(channel) = channel else {
        return;
    };
    let front = host::account();
    let known = match channel_known(front, channel).await {
        Some(true) => held(id, channel).await.filter(|_| host::account() == front),
        known => known,
    };
    if front_id(front).is_none() || known.is_none() {
        look_later(id);
        return;
    }
    let owner = attribute(front_id(front), known);
    if owner == Owner::Unknown {
        return;
    }
    let attributed = STATE.with_borrow_mut(|state| {
        state.seen.get_mut(&id).is_some_and(|entry| {
            entry.owner = entry.owner.or_else(|| owner.into());
            entry.owner.is_some()
        })
    });
    if attributed {
        spot_ghost(id);
        changed();
    }
}

fn history_mentions(entry: &Entry) -> HashSet<markup::Mention> {
    entry
        .changes
        .iter()
        .filter(|change| !change.removed)
        .flat_map(|change| markup::mentions(&change.text))
        .collect()
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Text(text) => Some(text.clone()),
        Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
        _ => None,
    }
    .filter(|text| !text.is_empty())
}

async fn rows(query: String, args: Vec<String>) -> Vec<Vec<Cell>> {
    match sql(query, args).await {
        Ok(rows) => rows.rows,
        Err(err) => {
            write(Level::Warn, &format!("reading the cache: {err:?}"));
            Vec::new()
        }
    }
}

fn names_in(snapshot: &Json, found: &mut Names) {
    let mut users = snapshot
        .get("mentions")
        .map_or_else(Vec::new, |value| value.items());
    users.extend(snapshot.get("author"));
    for user in users {
        let Some(id) = user.get("id").and_then(|id| id.unsigned()) else {
            continue;
        };
        let name = |key: &str| {
            user.get(key)
                .and_then(|value| value.text())
                .filter(|text| !text.is_empty())
        };
        if let Some(name) = name("global_name").or_else(|| name("username")) {
            found.users.insert(id, name);
        }
    }
}

async fn user_names(users: &[u64], guild: Option<u64>, found: &mut Names) {
    let marks = vec!["?"; users.len()].join(",");
    let query = format!(
        "SELECT k, json_extract(CAST(v AS TEXT), '$.global_name'), json_extract(CAST(v AS TEXT), '$.username') FROM users WHERE k IN ({marks})"
    );
    for row in rows(
        query,
        users.iter().map(|user| format!("{user:020}")).collect(),
    )
    .await
    {
        if let Some(user) = cell_text(row.first()).and_then(|key| key.parse::<u64>().ok())
            && let Some(name) = cell_text(row.get(1)).or_else(|| cell_text(row.get(2)))
        {
            found.users.insert(user, name);
        }
    }
    let Some(guild) = guild else {
        return;
    };
    let query = format!(
        "SELECT k, json_extract(CAST(v AS TEXT), '$.nick') FROM members WHERE k IN ({marks})"
    );
    let keys = users
        .iter()
        .map(|user| format!("{guild:020}:{user:020}"))
        .collect();
    for row in rows(query, keys).await {
        if let Some(user) =
            cell_text(row.first()).and_then(|key| key.split_once(':')?.1.parse::<u64>().ok())
            && let Some(nick) = cell_text(row.get(1))
        {
            found.nicks.insert((guild, user), nick);
        }
    }
}

async fn role_names(guild: u64, found: &mut Names) {
    let query = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = ? LIMIT 1";
    let roles = rows(query.to_owned(), vec![format!("{guild:020}")])
        .await
        .first()
        .and_then(|row| cell_text(row.first()))
        .and_then(|text| Json::parse(&text));
    let roles = roles.map_or_else(Vec::new, |roles| match roles.kind() {
        JsonKind::Object => roles.entries().into_iter().map(|(_, role)| role).collect(),
        _ => roles.items(),
    });
    for role in roles {
        if let Some(role_id) = role.get("id").and_then(|id| id.unsigned())
            && let Some(name) = role.get("name").and_then(|name| name.text())
        {
            found.roles.insert(role_id, name);
        }
    }
}

async fn resolve_names(id: u64) {
    let Some((guild, channel, mentions, snapshot)) = STATE.with_borrow(|state| {
        let entry = state.seen.get(&id)?;
        Some((
            entry.guild,
            entry.channel,
            history_mentions(entry),
            entry.message.clone(),
        ))
    }) else {
        return;
    };
    let guild = match (guild, channel) {
        (Some(guild), _) => Some(guild),
        (None, Some(channel)) => {
            let guild = channel_guild(channel).await.flatten();
            STATE.with_borrow_mut(|state| {
                if let Some(entry) = state.seen.get_mut(&id) {
                    entry.guild = entry.guild.or(guild);
                }
            });
            guild
        }
        (None, None) => None,
    };
    let mut found = Names::default();
    if let Some(snapshot) = snapshot.as_deref().and_then(Json::parse) {
        names_in(&snapshot, &mut found);
    }
    let users = mentions
        .iter()
        .filter_map(|mention| match mention {
            markup::Mention::User(user) => Some(*user),
            _ => None,
        })
        .collect::<Vec<_>>();
    if !users.is_empty() {
        user_names(&users, guild, &mut found).await;
    }
    if let Some(guild) = guild
        && mentions
            .iter()
            .any(|mention| matches!(mention, markup::Mention::Role(_)))
    {
        role_names(guild, &mut found).await;
    }
    for mention in &mentions {
        let markup::Mention::Channel(channel) = *mention else {
            continue;
        };
        let query =
            "SELECT json_extract(CAST(v AS TEXT), '$.name') FROM channels WHERE k LIKE ? LIMIT 1";
        if let Some(name) = rows(query.to_owned(), vec![format!("%:{channel:020}")])
            .await
            .first()
            .and_then(|row| cell_text(row.first()))
        {
            found.channels.insert(channel, name);
        }
    }
    learn_names(found);
    redraw_history(Some(id));
}

fn learn_names(found: Names) {
    NAMES.with_borrow_mut(|names| {
        if names.len() + found.len() > NAMES_LIMIT {
            *names = Names::default();
        }
        names.users.extend(found.users);
        names.nicks.extend(found.nicks);
        names.channels.extend(found.channels);
        names.roles.extend(found.roles);
    });
}

fn render_history(id: u64, entry: &Entry) -> Rendered {
    let color = entry.deleted_at.is_some().then_some(RED);
    let text = if HOST_MARKUP.get() {
        history_markup(entry)
    } else {
        let guild = entry.guild;
        let (text, missing) = NAMES.with_borrow_mut(|names| {
            let mut missing = false;
            for mention in history_mentions(entry) {
                missing |= names.asked.insert((guild.unwrap_or(0), mention));
            }
            (history_text(entry, &InGuild { names, guild }), missing)
        });
        if missing {
            defer(Hook::Names.into(), id);
        }
        text
    };
    Rendered {
        pieces: vec![Piece {
            text,
            color,
            icons: Vec::new(),
        }],
        tint: None,
    }
}

fn body_lost(snapshot: &str) -> bool {
    let Some(message) = Json::parse(snapshot) else {
        return false;
    };
    let number = |key: &str| message.get(key).and_then(|value| value.unsigned());
    let shown = |value: Json| match value.kind() {
        JsonKind::Null => false,
        JsonKind::Array => !value.items().is_empty(),
        JsonKind::Text => value.text().is_some_and(|text| !text.trim().is_empty()),
        _ => true,
    };
    CHAT_TYPES.contains(&number("type").unwrap_or(0))
        && number("flags").unwrap_or(0) & LOADING == 0
        && !message
            .fields(&BODY_FIELDS.map(str::to_owned))
            .into_iter()
            .flatten()
            .any(shown)
}

fn render_deleted(id: u64, entry: &Entry) -> Option<Rendered> {
    let pieces = if entry.message.as_deref().is_some_and(body_lost) {
        vec![Piece {
            text: NOT_KEPT.to_owned(),
            color: Some(MUTED_RED),
            icons: Vec::new(),
        }]
    } else {
        Vec::new()
    };
    let tint = looks::tint(id);
    (tint.is_some() || !pieces.is_empty()).then_some(Rendered { pieces, tint })
}

fn render_deleted_at(at: u64) -> Rendered {
    Rendered {
        pieces: vec![Piece {
            text: format!("deleted {}", clock(at)),
            color: Some(MUTED_RED),
            icons: Vec::new(),
        }],
        tint: None,
    }
}

struct MessageLogger;

module! {
    tags: Hook,
    impl Plugin for MessageLogger {
        async fn init() -> Result<(), String> {
            if Options::load().keep_across_restarts {
                keep_vouches();
            } else {
                erase();
            }
            host::define(settings_page());
            load_held();
            read_account();
            host::report(&sync());
            load_muted().await;
            load_ignored().await;
            Ok(())
        }

        async fn setting_changed(key: String, _value: Value) {
            host::report(&sync());
            if key == KEEP_ACROSS_RESTARTS {
                if !Options::load().keep_across_restarts {
                    erase();
                    return;
                }
                keep_vouches();
            }
            if key == looks::DELETE_STYLE {
                redraw(None);
                return;
            }
            if key == SORT_NEWEST {
                window::forget_sorting();
                return;
            }
            if key == SHOW_BUTTON {
                window::show_button();
                return;
            }
            if matches!(
                key.as_str(),
                IGNORE_SELF
                    | IGNORE_BOTS
                    | IGNORE_USERS
                    | IGNORE_CHANNELS
                    | IGNORE_GUILDS
                    | IGNORE_WEBHOOKS
                    | ALWAYS_LOG
                    | NEVER_LOG
                    | ALWAYS_DMS
            ) {
                redraw(None);
            }
            save().await;
            let switched = key == Toggle::MessageLogger.id();
            if switched || key == IGNORE_MUTED {
                load_muted().await;
            }
            if switched || key == IGNORE_CHANNELS {
                load_ignored().await;
            }
        }

        async fn setting_pressed(key: String) {
            match key.as_str() {
                EXPORT_LOG => export_log().await,
                CLEAR_SAVED => confirm_clear().await,
                SAVE_LOG => files::save_log().await,
                READ_LOG => files::read_log().await,
                _ => {}
            }
        }

        async fn account_switched(_user: u64) {
            host::report(&sync());
            read_account();
            look_anew();
            load_muted().await;
            load_ignored().await;
            redraw(None);
            window::refresh().await;
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match tag {
                Hook::Versions | Hook::Version(_) => versions::event(tag, &event),
                _ => window::event(tag, event).await,
            }
        }

        fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
            ensure_account();
            match tag {
                Hook::Delete => on_delete(payload),
                Hook::Bulk => on_bulk(payload),
                _ => Verdict::Keep,
            }
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            match tag {
                Hook::Ready => {
                    read_account();
                    look_anew();
                    load_muted().await;
                    load_ignored().await;
                }
                Hook::Mutes => {
                    sleep(MUTES_SETTLE_MS).await;
                    load_muted().await;
                }
                Hook::Create | Hook::Update | Hook::Delete | Hook::Bulk => on_missed(tag, payload),
                _ => {}
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            ensure_account();
            let options = Options::load();
            let entry = STATE.with_borrow(|state| {
                state
                    .seen
                    .get(&id)
                    .filter(|entry| !excluded_entry(&options, entry, state.account))
                    .cloned()
            })?;
            match tag {
                Hook::History if options.keep_edits && !entry.changes.is_empty() => {
                    Some(render_history(id, &entry))
                }
                Hook::Deleted => entry.deleted_at.and_then(|_| render_deleted(id, &entry)),
                Hook::Look => entry.deleted_at.and_then(|_| looks::render(id)),
                Hook::DeletedAt => entry.deleted_at.map(render_deleted_at),
                Hook::Bare | Hook::Gray => entry.deleted_at.map(|_| Rendered {
                    pieces: Vec::new(),
                    tint: None,
                }),
                _ => None,
            }
        }

        async fn discord_rewrite_response(
            tag: Hook,
            request: Request,
            status: u16,
            body: &Body,
        ) -> Option<Response> {
            ensure_account();
            match tag {
                Hook::MessagesGet => messages_page(&request, status, body).await,
                Hook::DeleteConfirm => {
                    delete_confirmed(&request, status).await;
                    None
                }
                _ => None,
            }
        }

        async fn deferred(tag: Hook, id: u64) {
            match tag {
                Hook::Names => resolve_names(id).await,
                Hook::Fill => fill_deleted(id, false).await,
                Hook::LookAgain => look_again().await,
                Hook::Restore => restore(id).await,
                Hook::BringBack => bring_back(id).await,
                Hook::Attribute => attribute_entry(id).await,
                Hook::Save => save_later().await,
                Hook::Ghost => window::ghost_banner(id).await,
                Hook::Bind => load_history().await,
                Hook::DirectChats => clearing::learn_chats().await,
                Hook::Fold => looks::fold_shown(),
                _ => {}
            }
        }

        fn action_visible(tag: Hook, message: &Message) -> bool {
            let Some(id) = message.id() else {
                return false;
            };
            match tag {
                Hook::Edits => versions::any(id),
                _ => clearing::shown(tag, id),
            }
        }

        async fn message_action(tag: Hook, child: Option<u32>, message: &Message) {
            match tag {
                Hook::LogMenu => menus::press_message(child, message).await,
                Hook::Edits => {
                    if let Some(id) = message.id() {
                        versions::open(id);
                    }
                }
                Hook::Highlight => {
                    if let Some(id) = message.id() {
                        looks::toggle_highlight(id);
                    }
                }
                _ => {
                    if let Some(id) = message.id() {
                        clearing::press(tag, id);
                    }
                }
            }
        }

        fn menu_action_visible(tag: Hook, target: MenuTarget, id: u64) -> bool {
            match tag {
                Hook::ClearLogged => clearing::offered(target, id),
                _ => ignore_shown(tag, target, id),
            }
        }

        fn menu_children(_tag: Hook, target: MenuTarget, id: u64) -> Vec<Choice> {
            menus::children(target, id)
        }

        async fn menu_action(tag: Hook, child: Option<u32>, target: MenuTarget, id: u64) {
            if tag == Hook::LogMenu {
                menus::press(child, target, id).await;
            } else if tag == Hook::ClearLogged {
                clearing::clear(target, id);
            } else if ignore_shown(tag, target, id) {
                toggle_listed(list_key(target), id).await;
            }
        }
    }
}
