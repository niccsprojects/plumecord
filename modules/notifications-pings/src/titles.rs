use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::incoming::{EVERY, Hooks};
use crate::rules::Kind;
use crate::sunbird::plugin::gateway::{Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, defer};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::{Hook, ToJson as _};

const TITLE: &str = "message-title";
const REPLY: u64 = 19;
const THREADS: std::ops::RangeInclusive<u64> = 10..=12;
const SERVERS: [&str; 2] = ["GUILD_CREATE@front", "GUILD_UPDATE@front"];
const PEOPLE: [&str; 2] = ["RELATIONSHIP_ADD@front", "RELATIONSHIP_UPDATE@front"];
const NAMES: &str = "SELECT 's' || k, json_extract(CAST(v AS TEXT), '$.properties.name') \
    FROM guilds UNION ALL SELECT 'p' || k, json_extract(CAST(v AS TEXT), '$.nickname') \
    FROM relationships";

pub struct Titles {
    _hooks: Rc<Hooks>,
    _title: Switch,
    _names: Vec<Subscription>,
}

#[derive(sunbird_sdk::ToJson)]
pub struct Title {
    names: Vec<String>,
    reply: Option<String>,
    server: Option<String>,
    thread: bool,
}

#[derive(Default)]
struct Names {
    servers: HashMap<u64, String>,
    people: HashMap<u64, String>,
}

thread_local! {
    static KNOWN: RefCell<Names> = RefCell::default();
}

pub fn hooks(incoming: Rc<Hooks>) -> Result<Titles, String> {
    let title = take(TITLE).map_err(|err| {
        format!(
            "this Discord version keeps its own titles on notifications ({})",
            err.name()
        )
    })?;
    let names = SERVERS
        .iter()
        .chain(&PEOPLE)
        .filter_map(|event| subscribe(Hook::Names.into(), event, EVERY).ok())
        .collect();
    defer(Hook::Names.into(), 0);
    Ok(Titles {
        _hooks: incoming,
        _title: title,
        _names: names,
    })
}

pub fn forget() {
    KNOWN.take();
}

fn text(json: &Json, key: &str) -> Option<String> {
    json.get(key)?.text().filter(|text| !text.is_empty())
}

pub async fn learn() {
    let Some(me) = current_user() else {
        return;
    };
    let found = match sql(NAMES.to_owned(), Vec::new()).await {
        Ok(found) => found.rows,
        Err(err) => {
            write(Level::Info, &format!("titles: no names read ({err})"));
            return;
        }
    };
    if current_user() != Some(me) {
        return;
    }
    KNOWN.with_borrow_mut(|known| {
        for row in found {
            let Ok([Field::Text(key), Field::Text(name)]) = <[Field; 2]>::try_from(row) else {
                continue;
            };
            let (sort, id) = key.split_at(1);
            let Ok(id) = id.parse() else {
                continue;
            };
            let names = if sort == "s" {
                &mut known.servers
            } else {
                &mut known.people
            };
            names.entry(id).or_insert(name);
        }
    });
}

pub fn told(payload: &Payload) {
    let json = payload.json();
    let Some(id) = json.get("id").and_then(|id| id.unsigned()) else {
        return;
    };
    KNOWN.with_borrow_mut(|known| {
        if payload.event().starts_with("GUILD") {
            let name = json
                .get("properties")
                .and_then(|properties| text(&properties, "name"))
                .or_else(|| text(&json, "name"));
            if let Some(name) = name {
                known.servers.insert(id, name);
            }
        } else if let Some(name) = text(&json, "nickname") {
            known.people.insert(id, name);
        } else {
            known.people.remove(&id);
        }
    });
}

fn called(user: &Json) -> Option<String> {
    text(user, "global_name").or_else(|| text(user, "username"))
}

pub fn title(message: &Json, kind: Kind, author: &Json, mentioned: &[Json]) -> Option<String> {
    let number = |json: &Json, key: &str| json.get(key)?.unsigned();
    KNOWN.with_borrow(|known| {
        let friend = |user: &Json| {
            (kind != Kind::Server)
                .then(|| known.people.get(&number(user, "id")?).cloned())
                .flatten()
        };
        let server = match number(message, "guild_id") {
            Some(server) => Some(known.servers.get(&server)?.clone()),
            None => None,
        };
        let reply = (number(message, "type") == Some(REPLY))
            .then(|| message.get("referenced_message")?.get("author"))
            .flatten()
            .and_then(|answered| {
                let id = number(&answered, "id");
                let nick = mentioned
                    .iter()
                    .find(|user| number(user, "id") == id)
                    .and_then(|user| text(&user.get("member")?, "nick"));
                nick.or_else(|| friend(&answered))
                    .or_else(|| called(&answered))
            });
        let title = Title {
            names: [friend(author), called(author)]
                .into_iter()
                .flatten()
                .collect(),
            reply,
            server,
            thread: number(message, "channel_type").is_some_and(|kind| THREADS.contains(&kind)),
        };
        Some(title.to_json())
    })
}
