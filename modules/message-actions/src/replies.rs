use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::hiding::{deleted_ids, hides_message, spot};
use crate::host::say_once;
use crate::local::{Seen, Spot, mentioned, replies_to};
use crate::sunbird::plugin::discord::Interceptor;
use crate::sunbird::plugin::entities::{Body, Message};
use crate::sunbird::plugin::gateway::{Payload, Subscription};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, current_place, open_url, toast};
use crate::{Hook, fields, history, in_hover_bar, message_row, watch};
use sunbird_sdk::Event;

const MAX_SEEN: usize = 4_000;
const REPLY: u64 = 19;
const MAX_PAGES: usize = 100;
const CACHED: &str = "SELECT CAST(v AS TEXT) FROM messages WHERE k > ? AND k < ? \
    ORDER BY k DESC LIMIT 100";
const INCLUDE_PINGS: &str = "includePings";
const INCLUDE_AUTHOR: &str = "includeAuthor";
const HIDE_BUTTON: &str = "hideButtonIfNoReply";
const SWITCHES: [(&str, &str, &str, bool); 3] = [
    (
        INCLUDE_PINGS,
        "Count mentions of the author",
        "Later messages that mention the author count as replies too",
        false,
    ),
    (
        INCLUDE_AUTHOR,
        "Count replies to the author's other messages",
        "Later replies to anything else the author wrote count too",
        false,
    ),
    (
        HIDE_BUTTON,
        "Hide the button without replies",
        "When off, it tells you if there is no reply",
        true,
    ),
];

pub struct Hooks {
    _jump: Switch,
    _events: Vec<Subscription>,
    _history: Interceptor,
    _row: Action,
    _bar: Option<Switch>,
}

thread_local! {
    static SEEN: RefCell<BTreeMap<u64, Seen>> = const { RefCell::new(BTreeMap::new()) };
    static PAGES: RefCell<Vec<Switch>> = const { RefCell::new(Vec::new()) };
}

pub fn settings() -> Vec<Spec> {
    SWITCHES
        .iter()
        .map(|&(key, title, description, default)| fields::switch(key, title, description, default))
        .collect()
}

pub fn hooks() -> Result<Hooks, String> {
    Ok(Hooks {
        _jump: take("jump-links")
            .map_err(|_| "Plumecord can't jump to a message in this Discord version")?,
        _events: watch(&[
            (Hook::ReplyCreate, Event::MessageCreate.name()),
            (Hook::ReplyDelete, Event::MessageDelete.name()),
            (Hook::ReplyBulk, Event::MessageDeleteBulk.name()),
        ])
        .ok_or("this Discord version does not hand out messages, so no replies are found")?,
        _history: history(Hook::ReplyPage),
        _row: message_row(Hook::JumpToReply, "Jump to Reply", "ArrowLargeDown")?,
        _bar: in_hover_bar(Hook::JumpToReply),
    })
}

fn seen_of(message: &Json) -> Option<Seen> {
    let author_of = |message: &Json| message.get("author")?.get("id")?.unsigned();
    let is_reply = message.get("type").and_then(|kind| kind.unsigned()) == Some(REPLY);
    Some(Seen {
        id: message.get("id")?.unsigned()?,
        channel: message.get("channel_id")?.unsigned()?,
        author: author_of(message)?,
        reply_to: message
            .get("message_reference")
            .filter(|_| is_reply)
            .and_then(|reference| reference.get("message_id")?.unsigned()),
        replied: message
            .get("referenced_message")
            .filter(|_| is_reply)
            .and_then(|replied| author_of(&replied)),
        mentions: mentioned(
            &message
                .get("content")
                .and_then(|content| content.text())
                .unwrap_or_default(),
        ),
    })
}

fn note(message: &Json) {
    let Some(seen) = seen_of(message) else {
        return;
    };
    let (id, channel) = (seen.id, seen.channel);
    let open = current_place().channel;
    SEEN.with_borrow_mut(|all| {
        all.insert(id, seen);
        if all.len() > MAX_SEEN {
            let other = all
                .values()
                .find(|seen| seen.channel != channel && Some(seen.channel) != open)
                .map(|seen| seen.id);
            if let Some(other) = other {
                all.remove(&other);
            } else {
                all.pop_first();
            }
        }
    });
}

pub fn created(payload: &Payload) {
    if let Some(message) = payload.message() {
        note(&message.json());
    }
}

pub fn page(body: &Body) {
    for message in body.messages() {
        note(&message.json());
    }
}

pub async fn catch_up() {
    let Some(channel) = current_place().channel else {
        return;
    };
    let range = [':', ';'].map(|end| format!("{channel:020}{end}")).to_vec();
    match sql(CACHED.to_owned(), range).await {
        Ok(found) => {
            for row in &found.rows {
                if let Some(Cell::Text(text)) = row.first()
                    && let Some(message) = Json::parse(text)
                {
                    note(&message);
                }
            }
        }
        Err(err) => write(
            Level::Info,
            &format!("find reply: the open channel is not read ({err:?})"),
        ),
    }
}

pub fn deleted(payload: &Payload) {
    SEEN.with_borrow_mut(|all| {
        for id in deleted_ids(payload) {
            all.remove(&id);
        }
    });
}

pub fn forget() {
    SEEN.take();
    PAGES.take();
}

fn replies(message: &Message) -> Vec<Spot> {
    let (Some(target), Some(author)) = (
        spot(message),
        message.author().and_then(|author| author.id()),
    ) else {
        return Vec::new();
    };
    SEEN.with_borrow(|all| {
        replies_to(
            target,
            author,
            all.range(target.id..)
                .map(|(_, seen)| seen)
                .filter(|seen| !hides_message(seen.id)),
            fields::is_on(INCLUDE_PINGS),
            fields::is_on(INCLUDE_AUTHOR),
        )
    })
    .into_iter()
    .map(|id| Spot { id, ..target })
    .collect()
}

fn page_through(replies: &[Spot]) {
    PAGES.take();
    if replies.len() < 2 {
        return;
    }
    let pages = replies
        .iter()
        .take(MAX_PAGES)
        .map_while(|reply| {
            take(&format!(
                "reply-page-{}-{}-{}",
                reply.guild.unwrap_or_default(),
                reply.channel,
                reply.id
            ))
            .inspect_err(|err| {
                write(
                    Level::Info,
                    &format!(
                        "find reply: no pages above the message box ({})",
                        err.name()
                    ),
                );
            })
            .ok()
        })
        .collect::<Vec<_>>();
    if pages.len() > 1 {
        toast("Use the bottom panel to navigate between replies.");
        PAGES.set(pages);
    }
}

pub fn row_shown(message: &Message) -> bool {
    !fields::is_on(HIDE_BUTTON) || !replies(message).is_empty()
}

pub fn jump(message: &Message) {
    let replies = replies(message);
    let Some(first) = replies.first() else {
        toast("Couldn't find a reply.");
        return;
    };
    if let Err(err) = open_url(&first.link()) {
        write(
            Level::Warn,
            &format!("find reply: Discord did not jump ({})", err.name()),
        );
        toast("Couldn't jump to the reply");
        return;
    }
    say_once(Level::Info, "find reply: asked Discord to jump, told once");
    page_through(&replies);
}
