use std::cell::RefCell;

use plumecord_sdk::Unavailable;
use sunbird_sdk::Event;

use crate::Hook;
use crate::faces::{Emoji, Known, emoji_in};
use crate::sunbird::plugin::discord::{Endpoint, Interceptor, Method, Request, Route, observe};
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::gateway::{Filter, Subscription, subscribe};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::ui::{Decorator, Glyph, GlyphArt, Piece, Rendered, decorate};

const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="8" fill="currentColor"/></svg>"#;
const MOST_REACTIONS: usize = 8;
const MOST_FACES: usize = 5;
const EVENTS: [(Hook, &str); 4] = [
    (Hook::Add, "MESSAGE_REACTION_ADD"),
    (Hook::Remove, "MESSAGE_REACTION_REMOVE"),
    (Hook::Clear, "MESSAGE_REACTION_REMOVE_ALL"),
    (Hook::ClearEmoji, "MESSAGE_REACTION_REMOVE_EMOJI"),
];

pub struct Watch {
    decorator: Decorator,
    _read: Interceptor,
    _events: Vec<Subscription>,
}

impl Watch {
    pub fn redraw(&self, id: Option<u64>) {
        self.decorator.invalidate(id);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        forget();
    }
}

thread_local! {
    static KNOWN: RefCell<Known> = RefCell::new(Known::default());
    static TOLD: RefCell<bool> = const { RefCell::new(false) };
}

pub fn watch() -> Result<Watch, Unavailable> {
    let decorator = decorate(Hook::Faces.into(), "message-content", 0).map_err(|_| {
        Unavailable::from("messages were not found in this Discord build, so no avatars show")
    })?;
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let events = EVENTS
        .into_iter()
        .chain([(Hook::Delete, Event::MessageDelete.name())])
        .map(|(hook, event)| subscribe(hook.into(), event, all))
        .collect::<Result<_, _>>()
        .map_err(|_| {
            Unavailable::from("reactions were not found in this Discord build, so no avatars show")
        })?;
    Ok(Watch {
        decorator,
        _read: observe(
            Hook::Read.into(),
            &Route {
                method: Some(Method::Get),
                endpoint: Endpoint::Named("reactors".to_owned()),
            },
        ),
        _events: events,
    })
}

pub fn forget() {
    KNOWN.take();
}

fn unsigned(json: &Json, key: &str) -> Option<u64> {
    json.get(key)?.unsigned()
}

fn text(json: &Json, key: &str) -> Option<String> {
    json.get(key)?.text().filter(|text| !text.is_empty())
}

fn emoji_of(json: &Json) -> Option<Emoji> {
    let emoji = json.get("emoji")?;
    let id = unsigned(&emoji, "id");
    let name = text(&emoji, "name").unwrap_or_default();
    (id.is_some() || !name.is_empty()).then_some(Emoji { id, name })
}

fn meet(known: &mut Known, user: &Json) -> Option<u64> {
    let id = unsigned(user, "id")?;
    known.meet(id, text(user, "avatar").as_deref());
    Some(id)
}

pub fn event(hook: Hook, json: &Json) -> Option<u64> {
    KNOWN.with_borrow_mut(|known| {
        if hook == Hook::Delete {
            known.clear(unsigned(json, "id")?);
            return None;
        }
        let message = unsigned(json, "message_id")?;
        let changed = match hook {
            Hook::Clear => known.clear(message),
            Hook::ClearEmoji => known.remove(message, &emoji_of(json)?, None),
            Hook::Remove => {
                known.remove(message, &emoji_of(json)?, Some(unsigned(json, "user_id")?))
            }
            _ => {
                if let Some(user) = json.get("member").and_then(|member| member.get("user")) {
                    meet(known, &user);
                }
                known.add(message, &emoji_of(json)?, unsigned(json, "user_id")?)
            }
        };
        changed.then_some(message)
    })
}

pub fn read(request: &Request, body: &Body) -> Option<u64> {
    let message = request.message?;
    let emoji = emoji_in(&request.path)?;
    let users = body.json()?.items();
    let changed = KNOWN.with_borrow_mut(|known| {
        let mut changed = false;
        for user in &users {
            changed |= meet(known, user).is_some_and(|id| known.add(message, &emoji, id));
        }
        changed
    });
    if changed && !TOLD.replace(true) {
        write(
            Level::Info,
            "who reacted: kept the people Discord loaded for a reaction, told once",
        );
    }
    changed.then_some(message)
}

fn picture(uri: String) -> Glyph {
    Glyph {
        art: GlyphArt::Svg(DOT.to_owned()),
        color: None,
        uri: Some(uri),
    }
}

const fn words(text: String) -> Piece {
    Piece {
        text,
        color: None,
        icons: Vec::new(),
    }
}

pub fn render(id: u64) -> Option<Rendered> {
    KNOWN.with_borrow(|known| {
        let pieces = known
            .reactions(id)
            .iter()
            .take(MOST_REACTIONS)
            .flat_map(|reaction| {
                let emoji = reaction.emoji.picture().map_or_else(
                    || words(reaction.emoji.name.clone()),
                    |uri| Piece {
                        icons: vec![picture(uri)],
                        ..words(String::new())
                    },
                );
                let faces = Piece {
                    icons: reaction
                        .people
                        .iter()
                        .filter_map(|person| known.face(*person))
                        .take(MOST_FACES)
                        .map(|uri| picture(uri.to_owned()))
                        .collect(),
                    ..words(String::new())
                };
                let more = reaction.people.len().saturating_sub(MOST_FACES);
                [Some(emoji), Some(faces)]
                    .into_iter()
                    .chain([(more > 0).then(|| words(format!("+{more}")))])
                    .flatten()
            })
            .collect::<Vec<_>>();
        (!pieces.is_empty()).then_some(Rendered { pieces, tint: None })
    })
}
