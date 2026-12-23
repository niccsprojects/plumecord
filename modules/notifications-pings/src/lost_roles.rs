use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use crate::sunbird::plugin::gateway::Payload;
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::settings::{Value, get as setting};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{PictureShape, notify, notify_picture};

pub const ROLES: &str = "roles";
const TITLE: &str = "You lost a role";
const MINE: &str = "SELECT substr(m.k, 1, 20), json_extract(CAST(m.v AS TEXT), '$.roles') \
    FROM members m WHERE m.k IN (SELECT k || ':' || printf('%020d', ?) FROM guilds)";
const NAMES: &str = "SELECT json_extract(CAST(g.v AS TEXT), '$.properties.name'), \
    json_extract(CAST(g.v AS TEXT), '$.properties.icon'), \
    (SELECT group_concat(json_extract(r.value, '$.name'), ', ') \
        FROM json_each(CAST(g.v AS TEXT), '$.roles') r \
        WHERE CAST(json_extract(r.value, '$.id') AS TEXT) IN (SELECT value FROM json_each(?2))) \
    FROM guilds g WHERE g.k = printf('%020d', ?1)";

type Roles = BTreeSet<String>;

thread_local! {
    static KNOWN: RefCell<HashMap<u64, Roles>> = RefCell::default();
}

pub fn forget() {
    KNOWN.take();
}

fn text(field: Option<&Field>) -> Option<String> {
    match field? {
        Field::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn listed(json: &str) -> Roles {
    json.split('"')
        .filter(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

pub async fn learn() {
    forget();
    let Some(me) = current_user() else {
        return;
    };
    let Ok(found) = sql(MINE.to_owned(), vec![me.to_string()]).await else {
        return;
    };
    if current_user() != Some(me) {
        return;
    }
    KNOWN.with_borrow_mut(|known| {
        for row in found.rows {
            let server = text(row.first()).and_then(|server| server.parse().ok());
            if let Some((server, roles)) = server.zip(text(row.get(1))) {
                known.entry(server).or_insert_with(|| listed(&roles));
            }
        }
    });
}

pub async fn changed(payload: &Payload, sticky: bool) {
    let json = payload.json();
    let user = json.get("user").and_then(|user| user.get("id")?.unsigned());
    if user.is_none() || user != current_user() {
        return;
    }
    let (Some(server), Some(roles)) = (
        json.get("guild_id").and_then(|id| id.unsigned()),
        json.get("roles"),
    ) else {
        return;
    };
    let now = roles
        .items()
        .iter()
        .filter_map(Json::text)
        .collect::<Roles>();
    let before = KNOWN.with_borrow_mut(|known| known.insert(server, now.clone()));
    let lost = before
        .unwrap_or_default()
        .difference(&now)
        .cloned()
        .collect::<Vec<_>>();
    if lost.is_empty() || matches!(setting(ROLES), Value::Switch(false)) {
        return;
    }
    let asked = vec![server.to_string(), format!("[\"{}\"]", lost.join("\",\""))];
    let row = sql(NAMES.to_owned(), asked)
        .await
        .ok()
        .and_then(|found| found.rows.into_iter().next())
        .unwrap_or_default();
    let place = text(row.first()).unwrap_or_else(|| "a server".to_owned());
    let body = text(row.get(2)).map_or_else(
        || format!("You lost a role in {place}"),
        |names| format!("You lost {names} in {place}"),
    );
    match text(row.get(1)) {
        Some(icon) => notify_picture(
            TITLE,
            Some(&body),
            sticky,
            &format!("https://cdn.discordapp.com/icons/{server}/{icon}.png?size=80"),
            PictureShape::Square,
        ),
        None => notify(TITLE, Some(&body), sticky),
    }
}
