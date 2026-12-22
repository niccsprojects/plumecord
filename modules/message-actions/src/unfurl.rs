use std::hash::{DefaultHasher, Hash, Hasher};

use crate::hiding::{hides_media, spot};
use crate::local::{bare_links, label, place_in};
use crate::sunbird::plugin::discord_write::{Write, WriteMethod, send};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::enqueue;
use crate::sunbird::plugin::ui::{Action, Choice, choose, toast};
use crate::{Hook, ToJson, answered, is_refused, items, message_row, say_once, turn};
use sunbird_sdk::Event;

const SUPPRESS_EMBEDS: u64 = 1 << 2;
const MAX_EMBEDS: usize = 10;
const NOTHING: &str = "Discord has no preview for that link";
const FAILED: &str = "Couldn't get the preview from Discord";

pub fn row() -> Result<Action, String> {
    message_row(Hook::ShowEmbed, "Show embed", "Link")
}

fn url_of(json: &Json) -> Option<String> {
    json.get("url")?.text()
}

fn missing(message: &Message) -> Vec<String> {
    let content = message.content().unwrap_or_default();
    if !content.contains("http") {
        return Vec::new();
    }
    let json = message.json();
    let shown = ["embeds", "attachments"]
        .iter()
        .flat_map(|key| items(&json, key))
        .filter_map(|item| url_of(&item))
        .collect::<Vec<_>>();
    bare_links(&content, &shown)
}

pub fn row_shown(message: &Message) -> bool {
    !message.id().is_some_and(hides_media) && !missing(message).is_empty()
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
    let picked = choose(Some("Show embed".to_owned()), None, rows).await?;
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
    let embeds = embeds.iter().map(Json::to_text).collect::<Vec<_>>();
    let flags = json
        .get("flags")
        .and_then(|flags| flags.unsigned())
        .filter(|flags| flags & SUPPRESS_EMBEDS != 0)
        .map_or_else(String::new, |flags| {
            format!(",\"flags\":{}", flags & !SUPPRESS_EMBEDS)
        });
    let update = format!(
        "{{{},\"embeds\":[{}]{flags}}}",
        spot.head(),
        embeds.join(",")
    );
    match enqueue(Event::MessageUpdate.name(), &update) {
        Ok(()) => say_once(Level::Info, "show embed: added a preview, told once"),
        Err(err) => {
            write(
                Level::Warn,
                &format!("show embed: Discord did not take the preview ({err:?})"),
            );
            toast(FAILED);
        }
    }
}
