use std::cell::Cell as Flag;
use std::collections::HashMap;

use sunbird_sdk::Event;

use crate::cache::{cached, channel_known};
use crate::entries::{HeldRow, STATE, forget, has_history, spot_ghost};
use crate::filters::{excluded, excluded_entry, own};
use crate::options::{KEEP_DELETED, Options, switch};
use crate::rules::released;
use crate::saving::{attribute_entry, changed, ensure_account};
use crate::sunbird::plugin::host::{current_user, defer, now, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::enqueue;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::current_place;
use crate::{
    FromJson as _, Hook, ToJson as _, Toggle, host, redraw, redraw_deleted, redraw_history,
};

const RESTORE_DELAY_MS: u32 = 300;
const LOOK_AGAIN_MS: u32 = 2_000;
const LOOKS: u32 = 6;
pub const PAGE_SLICE: usize = 8;
const HELD: &str = "held";
const SILENT: u64 = 1 << 12;

thread_local! {
    static LOOKING: Flag<bool> = const { Flag::new(false) };
}

pub fn mark_deleted(options: &Options, id: u64, channel: Option<u64>, guild: Option<u64>) -> bool {
    let marked = STATE.with_borrow_mut(|state| {
        if state.skipped.contains(&id) {
            return None;
        }
        let (author, bot, channel, guild, copy, pinged) =
            state
                .seen
                .get(&id)
                .map_or((None, None, channel, guild, false, false), |entry| {
                    (
                        entry.author,
                        entry.bot,
                        channel.or(entry.channel),
                        guild.or(entry.guild),
                        entry.message.is_some() && entry.author.is_some(),
                        entry.pinged,
                    )
                });
        let skipped = if copy {
            own(options, author, state.account)
                || excluded(options, author, channel, guild, bot, false, pinged)
        } else {
            excluded(options, None, channel, guild, None, false, false)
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filled {
    Yes,
    Missing,
    Unreadable,
}

pub async fn fill(id: u64, channel: Option<u64>) -> Filled {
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

pub fn look_later(id: u64) {
    let waiting = STATE.with_borrow_mut(|state| {
        let kept = state.seen.get(&id).is_some_and(has_history);
        kept && *state.unresolved.entry(id).or_insert(0) < LOOKS
    });
    if waiting && !LOOKING.replace(true) {
        defer(Hook::LookAgain.into(), 0);
    }
}

pub fn look_anew() {
    let waiting = STATE.with_borrow_mut(|state| {
        state.unresolved.values_mut().for_each(|looks| *looks = 0);
        !state.unresolved.is_empty()
    });
    if waiting && !LOOKING.replace(true) {
        defer(Hook::LookAgain.into(), 0);
    }
}

pub async fn look_again() {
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
        Some(channel) => channel_known(current_user(), channel).await != Some(true),
        None => false,
    }
}

pub async fn fill_deleted(id: u64, again: bool) {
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
    if !kept || (filled != Filled::Yes && options.ignore_self) {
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

pub fn unmark_deleted(id: u64) {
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

pub fn take_down(id: u64, channel: Option<u64>, guild: Option<u64>) -> bool {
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

pub fn take_down_all(rows: &[HeldRow]) {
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

pub fn reconcile() -> bool {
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

pub fn load_held() {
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

pub fn save_held() {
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

pub async fn restore(id: u64) {
    sleep(RESTORE_DELAY_MS).await;
    if let Some(message) = restorable(id) {
        show_again(&message);
    }
}

pub async fn bring_back(id: u64) {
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
