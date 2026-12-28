use std::hash::{DefaultHasher, Hash, Hasher};

use plumecord_sdk::in_front;

use crate::hiding::{hides_media, spot};
use crate::host::say_once;
use crate::json::items;
use crate::local::{bare_links, label, place_in, same_page};
use crate::sunbird::plugin::discord_write::{Write, WriteMethod, send};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::enqueue;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, Choice, choose, toast};
use crate::{Hook, ToJson, answered, clicked, is_refused, message_row, turn};
use sunbird_sdk::Event;

const SUPPRESS_EMBEDS: u64 = 1 << 2;
const MAX_EMBEDS: usize = 10;
const NOTHING: &str = "Discord has no preview for that link";
const FAILED: &str = "Couldn't get the preview from Discord";

#[expect(dead_code, reason = "the rows stay while the toggle holds them")]
pub struct Rows {
    actions: [Action; 2],
    places: [Option<Switch>; 2],
}

pub fn rows() -> Result<Rows, String> {
    let place = |hook: Hook| take(&format!("place-row-{}-before-link", u32::from(hook))).ok();
    Ok(Rows {
        places: [place(Hook::ShowEmbed), place(Hook::RemoveEmbed)],
        actions: [
            message_row(Hook::ShowEmbed, "Show Embed", "Image")?,
            message_row(Hook::RemoveEmbed, "Remove Embed", "ImageSpoiler")?,
        ],
    })
}

fn url_of(json: &Json) -> Option<String> {
    json.get("url")?.text()
}

fn urls(json: &Json, key: &str) -> Vec<String> {
    items(json, key).iter().filter_map(url_of).collect()
}

fn missing(message: &Message) -> Vec<String> {
    let json = message.json();
    if items(&json, "embeds").len() >= MAX_EMBEDS {
        return Vec::new();
    }
    let content = message.content().unwrap_or_default();
    let clicked = clicked(&json);
    if clicked.is_none() && !content.contains("http") {
        return Vec::new();
    }
    let mut shown = urls(&json, "embeds");
    shown.extend(urls(&json, "attachments"));
    match clicked {
        None => bare_links(&content, &shown),
        Some((_, true)) => Vec::new(),
        Some((link, false)) => {
            let is_bare = !shown.iter().any(|url| same_page(url, &link));
            is_bare.then_some(link).into_iter().collect()
        }
    }
}

pub fn show_shown(message: &Message) -> bool {
    !message.id().is_some_and(hides_media) && !missing(message).is_empty()
}

fn removable(message: &Message) -> Option<String> {
    let json = message.json();
    let (link, false) = clicked(&json)? else {
        return None;
    };
    let has_preview = urls(&json, "embeds")
        .iter()
        .any(|url| same_page(url, &link));
    let is_written = place_in(&message.content().unwrap_or_default(), &link).is_some();
    (has_preview && is_written).then_some(link)
}

pub fn remove_shown(message: &Message) -> bool {
    !message.id().is_some_and(hides_media) && removable(message).is_some()
}

pub fn remove(message: &Message) {
    let (Some(link), Some(spot)) = (removable(message), spot(message)) else {
        return;
    };
    let left = items(&message.json(), "embeds")
        .into_iter()
        .filter(|embed| !url_of(embed).is_some_and(|url| same_page(&url, &link)))
        .collect::<Vec<_>>();
    if put(&spot.head(), &left, "") {
        say_once(Level::Info, "show embed: took a preview off, told once");
    }
}

fn put(head: &str, embeds: &[Json], flags: &str) -> bool {
    let embeds = embeds.iter().map(Json::to_text).collect::<Vec<_>>();
    let update = format!("{{{head},\"embeds\":[{}]{flags}}}", embeds.join(","));
    let done = enqueue(&in_front(Event::MessageUpdate.name()), &update);
    if let Err(err) = &done {
        write(
            Level::Warn,
            &format!("show embed: Discord did not take the preview ({err:?})"),
        );
    }
    done.is_ok()
}

async fn pick(links: &[String]) -> Option<&String> {
    if let [link] = links {
        return Some(link);
    }
    let rows = links
        .iter()
        .map(|link| Choice {
            label: label(link),
            icon: None,
            danger: false,
        })
        .collect();
    let picked = choose(Some("Show the preview of".to_owned()), None, rows).await?;
    links.get(usize::try_from(picked).ok()?)
}

async fn ask(link: &str) -> Result<Vec<Json>, &'static str> {
    let mut hasher = DefaultHasher::new();
    ("unfurl", link).hash(&mut hasher);
    let id = hasher.finish();
    if is_refused(id) {
        return Err(NOTHING);
    }
    turn().await?;
    say_once(
        Level::Info,
        "show embed: asked Discord for a preview, told once",
    );
    let answer = send(Write {
        method: WriteMethod::Post,
        path: "/unfurler/embed-urls".to_owned(),
        body: Some(format!("{{\"urls\":{}}}", vec![link.to_owned()].to_json())),
    })
    .await;
    answered(id, &answer);
    let response = answer.map_err(|_| FAILED)?;
    if response.status != 200 {
        write(
            Level::Warn,
            &format!("show embed: Discord answered {}", response.status),
        );
        return Err(FAILED);
    }
    let embeds = Json::parse(&response.body)
        .map_or_default(|body| items(&body, "embeds"))
        .into_iter()
        .filter(|embed| embed.kind() == Kind::Object)
        .collect::<Vec<_>>();
    if embeds.is_empty() {
        return Err(NOTHING);
    }
    Ok(embeds)
}

pub async fn show(message: &Message) {
    let links = missing(message);
    let Some(spot) = spot(message) else {
        return;
    };
    let Some(link) = pick(&links).await else {
        return;
    };
    let new = match ask(link).await {
        Ok(new) => new,
        Err(why) => {
            toast(why);
            return;
        }
    };
    let content = message.content().unwrap_or_default();
    let json = message.json();
    let mut embeds = items(&json, "embeds");
    embeds.extend(new);
    embeds.truncate(MAX_EMBEDS);
    embeds.sort_by_key(|embed| url_of(embed).and_then(|url| place_in(&content, &url)));
    let flags = json
        .get("flags")
        .and_then(|flags| flags.unsigned())
        .filter(|flags| flags & SUPPRESS_EMBEDS != 0)
        .map_or_else(String::new, |flags| {
            format!(",\"flags\":{}", flags & !SUPPRESS_EMBEDS)
        });
    if put(&spot.head(), &embeds, &flags) {
        say_once(Level::Info, "show embed: added a preview, told once");
    } else {
        toast(FAILED);
    }
}
