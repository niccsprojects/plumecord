use std::cell::Cell as Flag;
use std::collections::HashSet;

use crate::cache::{channel_known, held};
use crate::entries::{
    AttachmentData, CHANGES_LIMIT, Change, Entry, STATE, has_history, is_ghost, last_at,
    slim_quoted, spot_ghost,
};
use crate::filters::{excluded, excluded_entry, pings};
use crate::keeping::{look_later, reconcile, save_held};
use crate::options::Options;
use crate::private_names::PrivateNames;
use crate::rules::{
    CAPS, Caps, DAY, Rows, SAVE_EVERY_MS, Size, clipped, elements, export, keep, owed, read_back,
    save_due, shown_to,
};
use crate::sunbird::plugin::host::{current_user, defer, now, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{copy, toast};
use crate::{FromJson as _, Hook, ToJson as _, clearing, files, looks, redraw, window};

pub const LOAD_SLICE: usize = 32;
const SAVE_SLICE: usize = 100;
const SAVED_SLACK: usize = 65_536;
const SLOW_SAVE_MS: u64 = 1_000;
const LOAD_WAIT_MS: u32 = 20;
pub const CLEAR_WAIT_MS: u32 = 100;
pub const CLEAR_CHECKS: u32 = 30;
pub const SETTLED: &str = "sunbird:settled";
pub const FULL: &str = "\"full\"";
pub const NO_SPACE: &str = "The disk is full, so the file of the log isn't emptied yet. Free some space and keep Discord open until then";
pub const STILL_IN_USE: &str = "The log won't show again. Another program still has its file open, it is emptied as soon as that is free";
pub const SAVED: &str = "history:";

const SAVED_CAPS: Caps = Caps {
    rows: CAPS.rows,
    bytes: CAPS.bytes - 1,
};

pub const VOUCHES: &str = "plumecord:vouches";

#[derive(Clone, Debug, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
pub struct SavedRow {
    pub id: u64,
    pub content: String,
    pub attachments: Vec<AttachmentData>,
    pub changes: Vec<Change>,
    pub deleted_at: Option<u64>,
    pub channel: Option<u64>,
    pub guild: Option<u64>,
    pub author: Option<u64>,
    #[json(default)]
    pub bot: Option<bool>,
    pub message: Option<String>,
    #[json(default)]
    pub owner: Option<u64>,
}

thread_local! {
    static DIRTY: Flag<bool> = const { Flag::new(false) };
    static ARMED: Flag<bool> = const { Flag::new(false) };
    static SAVE: Flag<u64> = const { Flag::new(0) };
    static LAST_SAVE: Flag<u64> = const { Flag::new(0) };
    static SAVED_LEN: Flag<usize> = const { Flag::new(0) };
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

pub fn changed() {
    looks::fold_soon();
    DIRTY.set(true);
    if !ARMED.replace(true) {
        defer(Hook::Save.into(), 0);
    }
}

pub async fn save_later() {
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

pub fn new_save() -> u64 {
    SAVE.set(SAVE.get() + 1);
    SAVE.get()
}

pub struct Kept {
    pub count: usize,
    pub json: String,
    pub bots: usize,
}

pub async fn kept_rows(account: u64, options: &Options) -> Kept {
    rows_with(account, options, None).await
}

pub async fn rows_to_share(account: u64) -> Kept {
    rows_with(account, &Options::load(), Some(&PrivateNames::load())).await
}

async fn rows_with(account: u64, options: &Options, names: Option<&PrivateNames>) -> Kept {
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
    write_rows(&mut rows, people, account, options, names).await;
    let from_people = rows.bytes();
    rows.share(SAVED_CAPS.for_bots());
    write_rows(&mut rows, bots, account, options, names).await;
    let bots = rows.bytes() - from_people;
    let (count, json) = rows.finish();
    SAVED_LEN.set(json.len());
    Kept { count, json, bots }
}

async fn write_rows(
    rows: &mut Rows,
    order: &[(bool, u64, u64)],
    account: u64,
    options: &Options,
    names: Option<&PrivateNames>,
) {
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
                    let mut row = saved_row(*id, entry);
                    if let Some(message) = names
                        .zip(entry.message.as_deref())
                        .and_then(|(names, message)| names.taken_out(message))
                    {
                        row.message = Some(message);
                    }
                    rows.add(|out| row.write_json(out));
                }
            }
        });
    }
}

pub async fn save() {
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

pub async fn export_log() {
    let Some(account) = files::account() else {
        return;
    };
    bound(account).await;
    let Kept { count, json, .. } = rows_to_share(account).await;
    copy(&export(account, now(), &json));
    let ending = if count == 1 { "" } else { "s" };
    toast(&format!("Copied {count} logged message{ending}"));
}

pub fn erase() {
    new_save();
    for key in storage::keys() {
        if key.starts_with(SAVED) {
            storage::delete(&key);
        }
    }
    storage::delete(VOUCHES);
}

pub fn keep_vouches() {
    if let Err(err) = storage::set(VOUCHES, "true") {
        write(Level::Warn, &format!("keeping link vouches: {err:?}"));
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the day count is a finite, non-negative whole number first"
)]
pub fn cutoff(options: &Options) -> u64 {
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

pub fn restored_row(mut row: SavedRow, account: u64, options: &Options) -> Option<Entry> {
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
    let pinged = snapshot
        .as_ref()
        .is_some_and(|message| pings(message, Some(account)));
    if excluded(
        options,
        row.author,
        row.channel,
        row.guild,
        bot,
        true,
        pinged,
    ) {
        return None;
    }
    let snapshot = snapshot.filter(|value| {
        row.author.is_some()
            && value.get("id").and_then(|id| id.unsigned()) == Some(row.id)
            && value
                .get("timestamp")
                .and_then(|value| value.text())
                .is_some()
            && value
                .get("author")
                .and_then(|author| author.get("id"))
                .and_then(|id| id.unsigned())
                == row.author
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
        message: row.message.filter(|_| snapshot.is_some()),
        owner: Some(owner),
        ghost: false,
        pinged,
    };
    entry.ghost = is_ghost(&entry, snapshot.as_ref());
    Some(entry)
}

pub fn merge(existing: &mut Entry, saved: Entry) {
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
    existing.pinged |= saved.pinged;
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

pub async fn bound(account: u64) {
    STATE.with_borrow_mut(|state| state.sign_in(account));
    load_history().await;
    while STATE.with_borrow(|state| state.loading) {
        sleep(LOAD_WAIT_MS).await;
    }
}

pub async fn load_history() {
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
    if kept.len() < rows.len() {
        changed();
    }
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

pub fn read_account() {
    bind(current_user());
}

pub fn ensure_account() {
    if STATE.with_borrow(|state| state.account.is_some()) {
        return;
    }
    if let Some(user) = current_user() {
        bind(Some(user));
    }
}

pub async fn attribute_entry(id: u64) {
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
    let front = current_user();
    let known = match channel_known(front, channel).await {
        Some(true) => held(id, channel).await.filter(|_| current_user() == front),
        known => known,
    };
    let (Some(owner), Some(known)) = (front, known) else {
        look_later(id);
        return;
    };
    if !known {
        return;
    }
    let attributed = STATE.with_borrow_mut(|state| {
        state.seen.get_mut(&id).is_some_and(|entry| {
            entry.owner = entry.owner.or(Some(owner));
            true
        })
    });
    if attributed {
        spot_ghost(id);
        changed();
    }
}
