use crate::files::{gif_alt, is_gif, json_text};
use crate::sunbird::plugin::discord::{Interceptor, Method, Route};
use crate::sunbird::plugin::discord_write::intercept_responses;
use crate::sunbird::plugin::entities::{Body, Message};
use crate::sunbird::plugin::gateway::{Filter, GatewayError, Subscription};
use crate::sunbird::plugin::json::Value;
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::rewrite::intercept;
use crate::{Hook, once};
use sunbird_sdk::{Api, Event};

const KEY: &str = "description";
const MEDIA: [&str; 3] = ["video", "image", "thumbnail"];

#[expect(
    dead_code,
    reason = "the hooks stay in place while the toggle holds them"
)]
pub struct Gifs {
    events: Vec<Subscription>,
    answers: Vec<Interceptor>,
}

pub fn hook() -> Result<Gifs, GatewayError> {
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let events = [Event::MessageCreate, Event::MessageUpdate]
        .into_iter()
        .map(|event| intercept(Hook::Gif.into(), event.name(), all))
        .collect::<Result<_, _>>()?;
    let answers = [
        (Some(Method::Get), Api::Messages),
        (Some(Method::Get), Api::Pins),
        (None, Api::Search),
    ]
    .into_iter()
    .map(|(method, api)| {
        intercept_responses(
            Hook::Gif.into(),
            &Route {
                method,
                endpoint: api.into(),
            },
        )
    })
    .collect();
    Ok(Gifs { events, answers })
}

pub fn describe_all(body: &Body) {
    let any = body.text().is_some_and(|text| {
        text.contains("gifv") || text.contains(".gif") || text.contains("image/gif")
    });
    if any {
        for message in body.messages() {
            describe(&message);
        }
    }
}

pub fn describe(message: &Message) {
    let message = message.json();
    describe_in(&message);
    for snapshot in items(&message, "message_snapshots") {
        if let Some(forwarded) = snapshot.get("message") {
            describe_in(&forwarded);
        }
    }
}

fn items(value: &Value, key: &str) -> Vec<Value> {
    value.get(key).map_or_default(|list| list.items())
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|text| text.text())
        .filter(|text| !text.is_empty())
}

fn describe_in(message: &Value) {
    for file in items(message, "attachments") {
        let name = text(&file, "filename").unwrap_or_default();
        if is_gif(&name, text(&file, "content_type").as_deref()) {
            set(&file, &name);
        }
    }
    for embed in items(message, "embeds") {
        if text(&embed, "type").as_deref() != Some("gifv") {
            continue;
        }
        let Some(page) = text(&embed, "url") else {
            continue;
        };
        for media in MEDIA.iter().filter_map(|key| embed.get(key)) {
            set(&media, &page);
        }
    }
}

fn set(media: &Value, from: &str) {
    if text(media, KEY).is_some() {
        return;
    }
    let Some(description) = gif_alt(from) else {
        return;
    };
    if media.set(KEY, &json_text(&description)) {
        once(Level::Info, "gif descriptions: described a GIF");
    } else {
        once(Level::Warn, "gif descriptions: refused, a GIF is read-only");
    }
}
