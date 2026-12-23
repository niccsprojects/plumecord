use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::hiding::{hides_message, spot};
use crate::local::{Seen, first_reply, mentioned};
use crate::sunbird::plugin::discord::Interceptor;
use crate::sunbird::plugin::entities::{Body, Message};
use crate::sunbird::plugin::gateway::{Payload, Subscription};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, open_url, toast};
use crate::{Hook, history, in_hover_bar, items, message_row, say_once, watch};
use sunbird_sdk::Event;

const MAX_SEEN: usize = 4_000;
const REPLY: u64 = 19;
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
        "Off, it always shows and tells you when there is no reply",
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
}

pub fn settings() -> Vec<Spec> {
    SWITCHES
        .iter()
        .map(|&(key, title, description, default)| Spec {
            key: key.to_owned(),
            title: title.to_owned(),
            description: Some(description.to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default,
                holds: None,
            }),
        })
        .collect()
}

fn switch(key: &str) -> bool {
    match get(key) {
        Value::Switch(on) => on,
        _ => false,
    }
}

pub fn hooks() -> Result<Hooks, String> {
    Ok(Hooks {
        _jump: take("jump-links")
            .map_err(|_| "Plumecord can't jump to a message in this Discord build")?,
        _events: watch(&[
            (Hook::ReplyCreate, Event::MessageCreate.name()),
            (Hook::ReplyDelete, Event::MessageDelete.name()),
            (Hook::ReplyBulk, Event::MessageDeleteBulk.name()),
        ])
        .ok_or("this Discord build does not hand out messages, so no replies are found")?,
        _history: history(Hook::ReplyPage),
        _row: message_row(Hook::JumpToReply, "Jump to reply", "ArrowLargeDown")?,
        _bar: in_hover_bar(Hook::JumpToReply),
    })
}

fn note(message: &Message) {
    let (Some(id), Some(channel), Some(author)) = (
        message.id(),
        message.channel(),
        message.author().and_then(|author| author.id()),
    ) else {
        return;
    };
    let is_reply = message.json().get("type").and_then(|kind| kind.unsigned()) == Some(REPLY);
    let seen = Seen {
        id,
        channel,
        author,
        reply_to: message.reply_to().filter(|_| is_reply),
        replied: message
            .referenced()
            .filter(|_| is_reply)
            .and_then(|replied| replied.author()?.id()),
        mentions: mentioned(&message.content().unwrap_or_default()),
    };
    SEEN.with_borrow_mut(|all| {
        all.insert(id, seen);
        if all.len() > MAX_SEEN {
            all.pop_first();
        }
    });
}

pub fn created(payload: &Payload) {
    if let Some(message) = payload.message() {
        note(&message);
    }
}

pub fn page(body: &Body) {
    body.messages().iter().for_each(note);
}

pub fn deleted(payload: &Payload) {
    SEEN.with_borrow_mut(|all| {
        if let Some(id) = payload.id() {
            all.remove(&id);
        }
        for id in items(&payload.json(), "ids")
            .iter()
            .filter_map(Json::unsigned)
        {
            all.remove(&id);
        }
    });
}

pub fn forget() {
    SEEN.take();
}

fn reply_link(message: &Message) -> Option<String> {
    let target = spot(message)?;
    let author = message.author()?.id()?;
    let id = SEEN.with_borrow(|all| {
        first_reply(
            target,
            author,
            all.range(target.id..)
                .map(|(_, seen)| seen)
                .filter(|seen| !hides_message(seen.id)),
            switch(INCLUDE_PINGS),
            switch(INCLUDE_AUTHOR),
        )
    })?;
    Some(crate::local::Spot { id, ..target }.link())
}

pub fn row_shown(message: &Message) -> bool {
    !switch(HIDE_BUTTON) || reply_link(message).is_some()
}

pub fn jump(message: &Message) {
    let Some(link) = reply_link(message) else {
        toast("No reply among the loaded messages");
        return;
    };
    if let Err(err) = open_url(&link) {
        write(
            Level::Warn,
            &format!("find reply: Discord did not jump ({})", err.name()),
        );
        toast("Couldn't jump to the reply");
        return;
    }
    say_once(Level::Info, "find reply: asked Discord to jump, told once");
}
