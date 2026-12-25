use std::collections::HashSet;

use sunbird_sdk::Event;

use crate::cache::channel_guild;
use crate::entries::{
    AttachmentData, CHANGES_LIMIT, Change, Entry, STATE, attachments_of, edited_at,
    edited_timestamp, forget, has_history, remember, remove, slim_json, spot_ghost,
};
use crate::exports::sunbird::plugin::rewrite_handler::Verdict;
use crate::filters::{excluded, excluded_entry, ignored, own, unwanted};
use crate::json::items;
use crate::keeping::{Filled, PAGE_SLICE, fill, fill_deleted, mark_deleted, unmark_deleted};
use crate::options::Options;
use crate::rules::{clipped, instant};
use crate::saving::{changed, ensure_account, read_account};
use crate::sunbird::plugin::discord::{Request, Response};
use crate::sunbird::plugin::entities::{Attachment, Body, Message};
use crate::sunbird::plugin::gateway::Payload;
use crate::sunbird::plugin::host::{defer, now, sleep};
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::{enqueue, set_raw_json};
use crate::{Hook, ToJson as _, Toggle, host, looks, redraw, redraw_history};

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

pub fn with_removed(message: &Json, old: Option<&Entry>, removed: &[AttachmentData]) -> Vec<Json> {
    let original = old
        .and_then(|entry| entry.message.as_deref())
        .and_then(Json::parse)
        .map_or_default(|value| items(&value, "attachments"));
    let mut attachments = items(message, "attachments");
    attachments.extend(original.into_iter().filter(|attachment| {
        attachment
            .get("id")
            .and_then(|id| id.unsigned())
            .is_some_and(|id| removed.iter().any(|gone| gone.id == id))
    }));
    attachments
}

pub fn put_back(id: u64, channel: u64, guild: Option<u64>, attachments: &[Json]) {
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

fn changes_after(
    keep_edits: bool,
    old: Option<&Entry>,
    content: &str,
    removed: &[AttachmentData],
    at: u64,
) -> (Vec<Change>, bool) {
    let mut changes = old.map_or_else(Vec::new, |entry| entry.changes.clone());
    let known = changes.len();
    if keep_edits && let Some(old) = old.filter(|old| old.content != content) {
        changes.push(earlier(old, &changes, at));
    }
    if !removed.is_empty() {
        let names = removed
            .iter()
            .map(|attachment| attachment.filename.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        changes.push(Change {
            text: clipped(&names).to_owned(),
            removed: true,
            at,
            since: None,
        });
    }
    let gained = changes.len() != known;
    let over = changes.len().saturating_sub(CHANGES_LIMIT);
    changes.drain(..over);
    (changes, gained)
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
            entry.pinged,
        )
    }) {
        return;
    }
    let at = now();
    let skipped = options.ignore_self_edits
        && author.is_some()
        && author == STATE.with_borrow(|state| state.account);
    let removed = old
        .as_ref()
        .filter(|_| options.keep_attachments && !skipped)
        .map_or_else(Vec::new, |old| removed_attachments(old, &message));
    let maybe_mine = options.ignore_self && STATE.with_borrow(|state| state.account.is_none());
    if !removed.is_empty() && !maybe_mine {
        let attachments = with_removed(&payload.json(), old.as_ref(), &removed);
        put_back(id, channel, message.guild(), &attachments);
    }
    let (changes, gained) = changes_after(
        options.keep_edits && !skipped,
        old.as_ref(),
        &content,
        &removed,
        at,
    );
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

pub fn on_delete(payload: &Payload) -> Verdict {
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
    let ids = items(bulk, "ids")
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

pub fn on_bulk(payload: &Payload) -> Verdict {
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

pub async fn messages_page(request: &Request, status: u16, body: &Body) -> Option<Response> {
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

pub async fn delete_confirmed(request: &Request, status: u16) {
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

pub fn on_missed(tag: Hook, payload: &Payload) {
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
