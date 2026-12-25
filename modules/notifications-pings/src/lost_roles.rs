use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use crate::gone::NOWHERE;
use crate::sunbird::plugin::discord::Request;
use crate::sunbird::plugin::gateway::Payload;
use crate::sunbird::plugin::host::{current_user, now, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::settings::{Value, get as setting};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{PictureShape, notify_picture};

pub const ROLES: &str = "roles";
pub const SERVERS: &str = "/guilds/";
const TITLE: &str = "You lost a role";
const OWN_FOR: u64 = 30_000;
const SETTLE_MS: u32 = 3_000;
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
    static OWN: RefCell<HashMap<u64, u64>> = RefCell::default();
}

pub fn forget() {
    KNOWN.take();
    OWN.take();
}

fn picked_in(path: &str, me: u64) -> Option<u64> {
    let path = path.split('?').next()?.strip_prefix(SERVERS)?;
    let (server, what) = path.split_once('/')?;
    let member = what.strip_prefix("members/").map(|member| {
        member
            .split_once("/roles/")
            .map_or(member, |(member, _)| member)
    });
    let mine = member.map_or(what == "onboarding-responses", |member| {
        member == "@me" || member.parse() == Ok(me)
    });
    mine.then(|| server.parse().ok()).flatten()
}

pub fn own_request(request: &Request, status: u16) {
    let server = current_user().and_then(|me| picked_in(&request.path, me));
    if let Some(server) = server.filter(|_| (200..300).contains(&status)) {
        OWN.with_borrow_mut(|own| own.insert(server, now().saturating_add(OWN_FOR)));
    }
}

pub fn text(field: Option<&Field>) -> Option<String> {
    match field? {
        Field::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn listed(roles: &Json) -> Roles {
    roles.items().iter().filter_map(Json::text).collect()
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
            let roles = text(row.get(1)).and_then(|roles| Json::parse(&roles));
            if let Some((server, roles)) = server.zip(roles) {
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
    let left = listed(&roles);
    let before = KNOWN.with_borrow_mut(|known| known.insert(server, left.clone()));
    let lost = before
        .unwrap_or_default()
        .difference(&left)
        .cloned()
        .collect::<Vec<_>>();
    if lost.is_empty() || matches!(setting(ROLES), Value::Switch(false)) {
        return;
    }
    sleep(SETTLE_MS).await;
    let own = OWN.with_borrow(|own| own.get(&server).is_some_and(|&until| until > now()));
    if own || user != current_user() {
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
    let icon = text(row.get(1)).map_or_default(|icon| {
        format!("https://cdn.discordapp.com/icons/{server}/{icon}.png?size=80")
    });
    notify_picture(
        TITLE,
        Some(&body),
        sticky,
        &format!("{icon}{NOWHERE}"),
        PictureShape::Square,
    );
}
