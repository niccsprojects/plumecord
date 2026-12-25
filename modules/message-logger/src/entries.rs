use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::events::{put_back, with_removed};
use crate::filters::{excluded_entry, own, pings};
use crate::ignoring::menu_row;
use crate::json::items;
use crate::keeping::{save_held, take_down};
use crate::options::{IGNORE_SELF, NOTIFY_GHOST_PINGS, Options, switch};
use crate::rules::{ghost_ping, shown_to};
use crate::saving::{
    CLEAR_CHECKS, CLEAR_WAIT_MS, FULL, NO_SPACE, SAVED, SETTLED, STILL_IN_USE, VOUCHES, bound,
    changed, ensure_account, new_save,
};
use crate::sunbird::plugin::entities::{Message, User};
use crate::sunbird::plugin::host::{defer, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{choose, toast};
use crate::{Hook, clearing, files, markup, redraw, window_on};

pub const LIMIT: usize = 8192;
pub const CHANGES_LIMIT: usize = 50;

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

const QUOTED_CARDS: [&str; 3] = ["embeds", "components", "message_snapshots"];

const UNUSED_AUTHOR_FIELDS: [&str; 5] = [
    "avatar_decoration_data",
    "collectibles",
    "clan",
    "primary_guild",
    "display_name_styles",
];

#[derive(Clone, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
pub struct AttachmentData {
    pub id: u64,
    pub filename: String,
}

#[derive(Clone, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
pub struct Change {
    pub text: String,
    pub removed: bool,
    pub at: u64,
    #[json(default)]
    pub since: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub content: String,
    pub attachments: Vec<AttachmentData>,
    pub changes: Vec<Change>,
    pub deleted_at: Option<u64>,
    pub channel: Option<u64>,
    pub guild: Option<u64>,
    pub author: Option<u64>,
    pub bot: Option<bool>,
    pub message: Option<String>,
    pub owner: Option<u64>,
    pub ghost: bool,
    pub pinged: bool,
}

impl Entry {
    pub fn by_bot(&self) -> bool {
        self.bot == Some(true)
    }
}

#[derive(Clone, Copy, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
pub struct HeldRow {
    pub id: u64,
    pub channel: u64,
    pub guild: Option<u64>,
    #[json(default)]
    pub owner: Option<u64>,
}

#[derive(Default)]
pub struct State {
    pub seen: HashMap<u64, Entry>,
    pub skipped: HashSet<u64>,
    pub account: Option<u64>,
    pub loaded: Option<u64>,
    pub loading: bool,
    pub held: HashMap<u64, HeldRow>,
    pub gone: HashSet<u64>,
    pub dropped: HashSet<u64>,
    pub unresolved: HashMap<u64, u32>,
}

impl State {
    pub fn sign_in(&mut self, account: u64) {
        if self.account.replace(account).is_none() && switch(IGNORE_SELF) {
            self.seen.retain(|_, entry| {
                entry.author != Some(account) || entry.owner.is_some() || entry.deleted_at.is_some()
            });
        }
    }

    pub fn skip(&mut self, id: u64) {
        if self.skipped.len() >= LIMIT {
            self.skipped.clear();
        }
        self.skipped.insert(id);
    }

    pub fn slot(&mut self, id: u64) -> &mut Entry {
        if !self.seen.contains_key(&id) && self.seen.len() >= LIMIT {
            self.evict();
        }
        self.seen.entry(id).or_default()
    }

    pub fn hold(&mut self, id: u64, channel: Option<u64>, guild: Option<u64>, owner: Option<u64>) {
        if let Some(channel) = channel {
            self.held.entry(id).or_insert(HeldRow {
                id,
                channel,
                guild,
                owner,
            });
        }
    }

    pub fn evict(&mut self) {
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
    pub static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn slim_json(message: &Message, previous: Option<&str>) -> Option<String> {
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

pub fn slim_quoted(message: &Json) -> bool {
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

pub fn edited_timestamp(snapshot: &str) -> Option<String> {
    edited_at(&Json::parse(snapshot)?)
}

pub fn edited_at(message: &Json) -> Option<String> {
    let ts = message.get("edited_timestamp")?.text()?;
    Some(
        ts.strip_suffix('Z')
            .map_or_else(|| ts.clone(), |base| format!("{base}+00:00")),
    )
}

pub fn attachments_of(message: &Message) -> Vec<AttachmentData> {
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

pub fn remember(options: &Options, message: &Message) -> bool {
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
        let account = state.account;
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
        entry.pinged = pings(&message.json(), account);
        has_history(entry)
    })
}

pub fn last_at(deleted_at: Option<u64>, changes: &[Change]) -> u64 {
    changes
        .iter()
        .map(|change| change.at)
        .fold(deleted_at.unwrap_or(0), u64::max)
}

pub const fn has_history(entry: &Entry) -> bool {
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
            items(snapshot, "mentions")
                .iter()
                .filter_map(|user| user.get("id")?.unsigned()),
        );
    }
    ids
}

pub fn is_ghost(entry: &Entry, snapshot: Option<&Json>) -> bool {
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

pub fn spot_ghost(id: u64) {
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

pub fn entry_from_json(id: u64, text: &str) -> Option<Entry> {
    let copy = Json::parse(text)?;
    if copy.get("id")?.unsigned()? != id {
        return None;
    }
    copy.get("timestamp")?.text()?;
    let author = copy.get("author")?;
    let attachments = items(&copy, "attachments")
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
    copy.remove_deep(&unused_fields(), None);
    Some(Entry {
        content: copy
            .get("content")
            .and_then(|content| content.text())
            .unwrap_or_default(),
        attachments,
        channel: copy.get("channel_id").and_then(|id| id.unsigned()),
        guild: copy.get("guild_id").and_then(|id| id.unsigned()),
        author: Some(author.get("id")?.unsigned()?),
        bot: Some(
            author
                .get("bot")
                .and_then(|bot| bot.boolean())
                .unwrap_or(false),
        ),
        message: Some(copy.to_text()),
        ..Entry::default()
    })
}

pub enum Forgotten {
    Nothing,
    Live,
    Deleted {
        channel: Option<u64>,
        guild: Option<u64>,
    },
}

pub fn drop_entry(id: u64) -> Forgotten {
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

pub fn forget(id: u64) -> Forgotten {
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

pub fn logged(id: u64) -> bool {
    ensure_account();
    let options = Options::load();
    STATE.with_borrow(|state| {
        state.seen.get(&id).is_some_and(|entry| {
            has_history(entry) && !excluded_entry(&options, entry, state.account)
        })
    })
}

pub fn remove(id: u64) {
    if !matches!(forget(id), Forgotten::Nothing) {
        changed();
    }
}

async fn clear_saved() {
    let Some(account) = files::account() else {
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
    clearing::forget_all(&ids);
    let saved = format!("{SAVED}{account}");
    if storage::get(&saved).is_some() {
        storage::delete(&saved);
    }
    storage::delete(&format!("{VOUCHES}:{account}"));
    save_held();
    let mut left = STILL_IN_USE;
    for _ in 0..CLEAR_CHECKS {
        left = match storage::get(SETTLED).as_deref() {
            Some("true") => {
                toast("Message log cleared");
                return;
            }
            Some(FULL) => NO_SPACE,
            _ => STILL_IN_USE,
        };
        sleep(CLEAR_WAIT_MS).await;
    }
    toast(left);
}

pub async fn confirm(title: &str, text: String) -> bool {
    let options = ["Clear", "Cancel"].map(|label| menu_row(label, None, label == "Clear").row);
    choose(Some(title.to_owned()), Some(text), options.to_vec()).await == Some(0)
}

pub async fn confirm_clear() {
    let text = "Deletes every message and edit kept for this account, saved ones included";
    if confirm("Clear the whole message log?", text.to_owned()).await {
        clear_saved().await;
    }
}
