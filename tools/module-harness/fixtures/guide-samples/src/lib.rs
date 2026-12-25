use std::cell::{Cell as Flag, RefCell};
use std::collections::{BTreeMap, HashMap};

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::discord::get;
use sunbird::plugin::entities::Message;
use sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use sunbird::plugin::host::{current_user, defer};
use sunbird::plugin::json::Value as Json;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::{Spec, Value};
use sunbird::plugin::storage;
use sunbird::plugin::stores::{Cell, find_message, sql};
use sunbird::plugin::ui::{
    Action, Choice, Decorator, MenuTarget, Piece, Rendered, choose, copy, decorate, toast,
};
use sunbird_sdk::{Decoration, Event};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Link,
    Name,
    Pins,
    Arrived,
    Length,
}

#[expect(dead_code, reason = "each part stays while its toggle holds it")]
struct Held {
    rows: [Action; 3],
    arrived: Subscription,
    lines: Decorator,
}

#[derive(Default, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Counts {
    copied: BTreeMap<String, u32>,
}

const LEAST: &str = "leastWords";
const STYLE: &str = "lineStyle";
const PREFIX: &str = "linePrefix";
const DOTS: &str = "lineDots";
const CLEAR: &str = "clearCounts";
const MOST_KNOWN: usize = 2_000;
const USERNAME: &str = "SELECT json_extract(CAST(v AS TEXT), '$.username') \
    FROM users WHERE k = printf('%020d', ?)";

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static WORDS: RefCell<HashMap<u64, usize>> = RefCell::new(HashMap::new());
    static ASKING: Flag<bool> = const { Flag::new(false) };
}

fn settings() -> Vec<Spec> {
    vec![
        fields::number(LEAST, "Least words", "Shorter messages get no line", 50.0),
        fields::select(
            STYLE,
            "Line",
            "",
            &[("words", "Words"), ("minutes", "Reading time")],
        ),
        fields::text(PREFIX, "Text before it", "Empty for none", ""),
        fields::switch(DOTS, "Dots around it", "", false),
        fields::button(CLEAR, "Forget the counts", "How often you copied a name"),
    ]
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::GuideSamples => Ok(Held {
            rows: [
                rows::message(Hook::Link, "Copy Link as Markdown", "Link")?,
                rows::menu(Hook::Name, MenuTarget::User, "Copy Username", "Copy")?,
                rows::menu(
                    Hook::Pins,
                    MenuTarget::Channel,
                    "Count Pins",
                    "ClipboardList",
                )?,
            ],
            arrived: arrived()?,
            lines: lines()?,
        }),
    }
}

fn arrived() -> Result<Subscription, Unavailable> {
    let every = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    subscribe(Hook::Arrived.into(), Event::MessageCreate.name(), every)
        .map_err(|_| "this Discord build does not say when a message arrives".into())
}

fn lines() -> Result<Decorator, Unavailable> {
    decorate(Hook::Length.into(), Decoration::MessageContent.name(), 0)
        .map_err(|_| "the place under a message was not found in this Discord build".into())
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

fn redraw(message: Option<u64>) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(held) = switchboard.held(Toggle::GuideSamples) {
            held.lines.invalidate(message);
        }
    });
}

fn learn(message: u64, text: &str) {
    WORDS.with_borrow_mut(|words| {
        if words.len() >= MOST_KNOWN {
            words.clear();
        }
        words.insert(message, text.split_whitespace().count());
    });
}

fn line(words: usize) -> Option<String> {
    let least = fields::number_of(LEAST).unwrap_or(50.0);
    let minutes = fields::text_of(STYLE) == "minutes";
    let dots = fields::is_on(DOTS);
    let words = u32::try_from(words).ok()?;
    if f64::from(words) < least {
        return None;
    }
    let line = if minutes {
        format!("{} min", words.div_ceil(200))
    } else {
        format!("{words} words")
    };
    let line = format!("{}{line}", fields::text_of(PREFIX));
    Some(if dots { format!("· {line} ·") } else { line })
}

async fn username(user: u64) -> Option<String> {
    let found = sql(USERNAME.to_owned(), vec![user.to_string()]).await;
    let found = found
        .inspect_err(|why| write(Level::Warn, &format!("reading a name failed: {why}")))
        .ok()?;
    match found.rows.into_iter().next()?.into_iter().next()? {
        Cell::Text(name) => Some(name),
        _ => None,
    }
}

fn counts_key() -> Option<String> {
    current_user().map(|user| format!("counts:{user}"))
}

fn counts(key: &str) -> Counts {
    storage::get(key)
        .and_then(|json| Counts::parse(&json))
        .unwrap_or_default()
}

fn count(name: &str) {
    let Some(key) = counts_key() else {
        return;
    };
    let mut counts = counts(&key);
    *counts.copied.entry(name.to_owned()).or_default() += 1;
    if storage::set(&key, &counts.to_json()).is_err() {
        write(Level::Warn, "the counts were not saved");
    }
}

async fn clear() {
    let Some(key) = counts_key() else {
        return;
    };
    let button = |label: &str, danger: bool| Choice {
        label: label.to_owned(),
        icon: None,
        danger,
    };
    let picked = choose(
        Some("Forget the counts?".to_owned()),
        Some("This can't be undone.".to_owned()),
        vec![button("Forget", true), button("Cancel", false)],
    )
    .await;
    if picked == Some(0) {
        storage::delete(&key);
    }
}

async fn pins(channel: u64) -> Result<usize, String> {
    let answer = get(format!("/channels/{channel}/messages/pins")).await?;
    if answer.status != 200 {
        return Err(format!("Discord answered {}", answer.status));
    }
    let pins = Json::parse(&answer.body)
        .and_then(|body| body.get("items"))
        .ok_or("Discord answered something else")?;
    Ok(pins.items().len())
}

async fn count_pins(channel: u64) {
    if ASKING.replace(true) {
        return;
    }
    let pins = pins(channel).await;
    ASKING.set(false);
    match pins {
        Ok(pins) => toast(&format!("{pins} pins")),
        Err(why) => {
            write(Level::Warn, &format!("counting pins: {why}"));
            toast("Couldn't load the pins");
        }
    }
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(settings());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
            redraw(None);
        }

        async fn setting_pressed(key: String) {
            if key == CLEAR {
                clear().await;
            }
        }

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            if tag == Hook::Arrived
                && let (Some(id), Some(text)) = (payload.id(), payload.content())
            {
                learn(id, &text);
                redraw(Some(id));
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            let Some(words) = WORDS.with_borrow(|words| words.get(&id).copied()) else {
                defer(tag.into(), id);
                return None;
            };
            Some(Rendered {
                pieces: vec![Piece {
                    text: line(words)?,
                    color: None,
                    icons: Vec::new(),
                }],
                tint: None,
            })
        }

        async fn deferred(tag: Hook, id: u64) {
            if tag == Hook::Length
                && let Some(message) = find_message(id).await
            {
                learn(id, &message.content().unwrap_or_default());
                redraw(Some(id));
            }
        }

        async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
            if tag == Hook::Link
                && let (Some(channel), Some(id)) = (message.channel(), message.id())
            {
                let server = message.guild().map_or_else(|| "@me".to_owned(), |id| id.to_string());
                copy(&format!("[message](https://discord.com/channels/{server}/{channel}/{id})"));
                toast("Copied");
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
            match tag {
                Hook::Name => match username(id).await {
                    Some(name) => {
                        copy(&name);
                        count(&name);
                    }
                    None => toast("Discord does not know this name yet"),
                },
                Hook::Pins => count_pins(id).await,
                _ => {}
            }
        }
    }
}
