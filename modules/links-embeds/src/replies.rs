use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};

use plumecord_sdk::{Kept, in_front, quoted};

use crate::host::say_once;
use crate::json::{items, text, unsigned};
use crate::links::{MessageLink, Place, message_links, without_outside_links};
use crate::previews::{self, Ask, Original, Want, partial};
use crate::rules::tip;
use crate::sunbird::plugin::gateway::GatewayError;
use crate::sunbird::plugin::host::defer;
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::rewrite::enqueue;
use crate::sunbird::plugin::settings::{Spec, Value, get as setting};
use crate::sunbird::plugin::stores::find_message;
use crate::sunbird::plugin::ui::{Decorator, Rendered, decorate};
use crate::{Hook, Toggle, fields, is_on, people};
use sunbird_sdk::Event;

const MOST_KNOWN: usize = 2_000;
const MOST_TIPS: usize = 1_000;
const MOST_MISSING: usize = 200;
const REPLY: u64 = 19;
const LEFT_OUT: &str = "From someone you blocked or ignored";
const PLACES: [(Hook, &str, &str); 2] = [
    (Hook::LinkTip, "onLink", "message-link-tooltip"),
    (Hook::ReplyTip, "onReply", "reply-tooltip"),
];

#[derive(Clone, Copy)]
struct Known {
    link: MessageLink,
    near: bool,
}

struct Missing {
    id: u64,
    link: MessageLink,
}

#[derive(Clone)]
struct Tip {
    author: Option<u64>,
    text: String,
    row: Option<String>,
}

struct State {
    known: Kept<Known>,
    tips: Kept<Tip>,
    asked: HashSet<u64>,
    pointed: HashSet<u64>,
    missing: VecDeque<Missing>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            known: Kept::new(MOST_KNOWN),
            tips: Kept::new(MOST_TIPS),
            asked: HashSet::new(),
            pointed: HashSet::new(),
            missing: VecDeque::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static DECORATORS: RefCell<Vec<(Hook, Decorator)>> = const { RefCell::new(Vec::new()) };
}

pub fn settings() -> Vec<Spec> {
    [
        ("onLink", "Links", "Point at a link to a message to read it"),
        (
            "onReply",
            "Replies",
            "Point at the line above a reply to read the original",
        ),
    ]
    .into_iter()
    .map(|(key, title, description)| fields::switch(key, title, description, true))
    .collect()
}

pub fn enable_tooltips() -> Result<(), String> {
    previews::watch()?;
    PLACES
        .iter()
        .any(|&(hook, _, place)| decorate(hook.into(), place, 0).is_ok())
        .then_some(())
        .ok_or_else(|| {
            "links and replies were not found in this Discord version, so they get no tooltip"
                .to_owned()
        })
}

pub fn sync() {
    let on = is_on(Toggle::MessageLinkTooltip);
    DECORATORS.with_borrow_mut(|held| {
        for (hook, key, place) in PLACES {
            let wanted = on && !matches!(setting(key), Value::Switch(false));
            let known = held.iter().any(|(other, _)| *other == hook);
            if wanted && !known {
                match decorate(hook.into(), place, 0) {
                    Ok(decorator) => held.push((hook, decorator)),
                    Err(_) if hook == Hook::LinkTip => say_once(
                        Level::Warn,
                        "message tooltips: this Discord version shows none on links",
                    ),
                    Err(_) => say_once(
                        Level::Warn,
                        "message tooltips: this Discord version shows none on replies",
                    ),
                }
            } else if !wanted {
                held.retain(|(other, _)| *other != hook);
            }
        }
    });
    if !on && !is_on(Toggle::ValidReply) {
        STATE.take();
    }
}

pub fn redraw(id: Option<u64>) {
    DECORATORS.with_borrow(|held| {
        for (_, decorator) in held {
            decorator.invalidate(id);
        }
    });
    previews::redraw_row(id);
}

pub fn forget() {
    STATE.take();
    redraw(None);
}

pub fn deleted(id: u64) {
    let shown = STATE.with_borrow_mut(|state| {
        state.known.remove(id);
        state.missing.retain(|missing| missing.id != id);
        state.tips.remove(id).is_some()
    });
    if shown {
        redraw(Some(id));
    }
}

pub fn names(message: &Json) -> Vec<(u64, String)> {
    items(message, "mentions")
        .iter()
        .filter_map(|user| {
            let name = text(user, "global_name").or_else(|| text(user, "username"))?;
            Some((unsigned(user, "id")?, name))
        })
        .collect()
}

fn tip_of(message: &Json) -> Option<Tip> {
    let author = message.get("author")?;
    let text = tip(
        &text(&author, "global_name").or_else(|| text(&author, "username"))?,
        &text(message, "content").unwrap_or_default(),
        items(message, "attachments").len(),
        &names(message),
    );
    Some(Tip {
        author: unsigned(&author, "id"),
        text,
        row: previews::row(message),
    })
}

pub fn row(id: u64) -> Option<String> {
    STATE.with_borrow(|state| {
        let tip = state.tips.all.get(&id)?;
        tip.row.clone().filter(|_| !people::left_out(tip.author))
    })
}

pub fn is_left_out(id: u64) -> bool {
    STATE.with_borrow(|state| {
        let tip = state.tips.all.get(&id);
        tip.is_some_and(|tip| people::left_out(tip.author))
    })
}

#[must_use]
pub fn is_near(id: u64) -> bool {
    STATE.with_borrow(|state| state.known.all.get(&id).is_some_and(|known| known.near))
}

pub fn pointed(id: u64) {
    let first = STATE.with_borrow_mut(|state| {
        if state.pointed.len() >= MOST_KNOWN {
            state.pointed.clear();
        }
        state.pointed.insert(id)
    });
    if first {
        defer(Hook::Point.into(), id);
    }
}

pub fn point_again() {
    STATE.with_borrow_mut(|state| state.pointed.clear());
    previews::redraw_row(None);
}

pub fn note(message: &Json) -> bool {
    remember(message).is_some_and(|link| previews::queue(link, Want::Reply, Ask::Nobody))
}

pub fn remember(message: &Json) -> Option<MessageLink> {
    let tooltips = is_on(Toggle::MessageLinkTooltip);
    let mut changed = None;
    let missing = STATE.with_borrow_mut(|state| {
        let id = unsigned(message, "id")?;
        let channel = unsigned(message, "channel_id")?;
        let guild = unsigned(message, "guild_id");
        let content = message.get("content").and_then(|content| content.text());
        if tooltips && let Some(content) = &content {
            for link in message_links(content) {
                let near = link.channel == channel;
                state.known.insert(link.message, Known { link, near });
            }
            if state.tips.all.contains_key(&id)
                && let Some(tip) = tip_of(message)
            {
                state.tips.insert(id, tip);
                changed = Some(id);
            }
        }
        if unsigned(message, "type") != Some(REPLY) {
            return None;
        }
        let reference = message.get("message_reference")?;
        let link = MessageLink {
            guild: unsigned(&reference, "guild_id").or(guild),
            channel: unsigned(&reference, "channel_id").unwrap_or(channel),
            message: unsigned(&reference, "message_id")?,
        };
        if link.channel != channel {
            return None;
        }
        if tooltips {
            state.known.insert(link.message, Known { link, near: true });
        }
        match message.get("referenced_message") {
            Some(original) if original.kind() == JsonKind::Object => {
                if tooltips
                    && !state.tips.all.contains_key(&link.message)
                    && let Some(tip) = tip_of(&original)
                {
                    state.tips.insert(link.message, tip);
                    changed = Some(link.message);
                }
                None
            }
            None if is_on(Toggle::ValidReply) => {
                if state.missing.len() >= MOST_MISSING {
                    state.missing.pop_front();
                }
                state.missing.retain(|missing| missing.id != id);
                state.missing.push_back(Missing { id, link });
                Some(link)
            }
            _ => None,
        }
    });
    if changed.is_some() {
        redraw(changed);
    }
    missing
}

pub fn render(id: u64) -> Option<Rendered> {
    let (tip, ask) = STATE.with_borrow_mut(|state| {
        let tip = state.tips.all.get(&id).cloned();
        if state.asked.len() >= MOST_KNOWN {
            state.asked.clear();
        }
        let ask = tip.is_none() && state.asked.insert(id);
        (tip, ask)
    });
    if ask {
        defer(Hook::Tip.into(), id);
    }
    let text = tip
        .map(|tip| {
            if people::left_out(tip.author) {
                LEFT_OUT.to_owned()
            } else {
                tip.text
            }
        })
        .or_else(|| previews::tip_is_loading(id).then(|| "Loading...".to_owned()));
    text.map(previews::rendered)
}

pub async fn find(id: u64, ask: Ask) {
    let (known, missing) = STATE.with_borrow(|state| {
        let missing = state
            .missing
            .iter()
            .find(|missing| missing.link.message == id);
        (
            state.known.all.get(&id).copied(),
            missing.map(|missing| missing.link),
        )
    });
    if let Some(link) = missing {
        previews::queue(link, Want::Reply, ask);
    }
    let link = match known {
        Some(known) => Some(known.link),
        None => find_message(id).await.and_then(|message| {
            Some(MessageLink {
                guild: unsigned(&message.json(), "guild_id"),
                channel: message.channel()?,
                message: id,
            })
        }),
    };
    if let Some(link) = link
        && is_on(Toggle::MessageLinkTooltip)
        && previews::queue(link, Want::Tip, ask)
        && ask == Ask::Discord
    {
        redraw(Some(id));
    }
    previews::load().await;
}

pub fn quote(message: &Json) -> Option<String> {
    let copy = Json::parse(&message.to_text())?;
    let content = without_outside_links(&text(message, "content").unwrap_or_default());
    copy.set("content", &quoted(&content));
    copy.set("embeds", "[]");
    copy.set("components", "[]");
    for key in [
        "activity",
        "application",
        "call",
        "interaction",
        "interaction_metadata",
        "message_snapshots",
        "poll",
        "referenced_message",
        "thread",
    ] {
        copy.remove(key);
    }
    Some(copy.to_text())
}

pub fn loaded(link: &MessageLink, original: &Original, place: &Place) {
    if is_on(Toggle::MessageLinkTooltip) {
        let shown = STATE.with_borrow_mut(|state| {
            let near = state
                .known
                .all
                .get(&link.message)
                .is_some_and(|known| known.near);
            let shown = near || !place.age_restricted;
            if shown {
                let linked = &original.linked;
                let tip = tip(
                    &linked.author,
                    &linked.content,
                    linked.files + linked.pictures.len(),
                    &original.names,
                );
                let row = original.row.clone();
                state.tips.insert(
                    link.message,
                    Tip {
                        author: original.author,
                        text: tip,
                        row,
                    },
                );
            }
            shown
        });
        if shown {
            redraw(Some(link.message));
        }
    }
    let waiting = waiting(link);
    if let Some(quote) = &original.quote {
        give(waiting, quote);
    }
}

pub fn gone(link: &MessageLink) {
    give(waiting(link), "null");
}

fn waiting(link: &MessageLink) -> VecDeque<Missing> {
    STATE.with_borrow_mut(|state| {
        let (found, left) = std::mem::take(&mut state.missing)
            .into_iter()
            .partition::<VecDeque<_>, _>(|missing| missing.link == *link);
        state.missing = left;
        found
    })
}

fn give(waiting: VecDeque<Missing>, quote: &str) {
    if !is_on(Toggle::ValidReply) {
        return;
    }
    for missing in waiting {
        let Missing { id, link } = missing;
        let update = partial(id, link.channel, link.guild, "referenced_message", quote);
        match enqueue(&in_front(Event::MessageUpdate.name()), &update) {
            Ok(()) => say_once(
                Level::Info,
                "missing replies: gave Discord an original it had not loaded, told once",
            ),
            Err(GatewayError::Refused) => say_once(
                Level::Warn,
                "missing replies: an original was refused for a link in it, told once",
            ),
            Err(_) => say_once(
                Level::Warn,
                "missing replies: Discord did not take an original, told once",
            ),
        }
    }
}
