use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use plumecord_sdk::{Overwrite, channel_permissions};

use crate::cache::{cell_text, rows};
use crate::entries::Entry;
use crate::json::{items, unsigned};
use crate::markup::Mention;
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::stores::Cell;
use crate::window::guild_of;
use crate::{markup, times};

const LIMIT: usize = 4096;
const UNKNOWN_ROLE: &str = "unknown-role";
const VIEW_CHANNEL: u64 = 1 << 10;
const USERS: &str = "SELECT k, coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
    json_extract(CAST(v AS TEXT), '$.username')) FROM users \
    WHERE k IN (SELECT printf('%020d', value) FROM json_each(?))";
const CHANNELS: &str = "SELECT substr(c.k, 22), json_extract(CAST(c.v AS TEXT), '$.name'), \
    substr(c.k, 1, 20), json_extract(CAST(g.v AS TEXT), '$.properties.owner_id'), \
    json_extract(CAST(g.v AS TEXT), '$.roles'), json_extract(CAST(m.v AS TEXT), '$.roles'), \
    CASE WHEN json_extract(CAST(c.v AS TEXT), '$.type') IN (10, 11, 12) \
    THEN CAST(p.v AS TEXT) ELSE CAST(c.v AS TEXT) END \
    FROM channels c LEFT JOIN guilds g ON g.k = substr(c.k, 1, 20) \
    LEFT JOIN members m ON m.k = substr(c.k, 1, 21) || printf('%020d', ?2) \
    LEFT JOIN channels p ON p.k = substr(c.k, 1, 21) || printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER)) \
    WHERE substr(c.k, 22) IN (SELECT printf('%020d', value) FROM json_each(?1))";
const ROLES: &str = "SELECT json_extract(r.value, '$.id'), json_extract(r.value, '$.name'), g.k \
    FROM guilds g, json_each(CAST(g.v AS TEXT), '$.roles') r \
    WHERE g.k IN (SELECT printf('%020d', value) FROM json_each(?))";

#[derive(Default)]
pub struct Names {
    users: HashMap<u64, String>,
    channels: HashMap<u64, String>,
    roles: HashMap<u64, String>,
    servers: HashSet<u64>,
}

pub struct InGuild<'a> {
    names: &'a Names,
    guild: Option<u64>,
}

impl markup::Names for InGuild<'_> {
    fn user(&self, id: u64) -> Option<&str> {
        self.names.users.get(&id).map(String::as_str)
    }

    fn channel(&self, id: u64) -> Option<&str> {
        self.names.channels.get(&id).map(String::as_str)
    }

    fn role(&self, id: u64) -> Option<&str> {
        let listed = self
            .guild
            .is_some_and(|guild| self.names.servers.contains(&guild));
        self.names
            .roles
            .get(&id)
            .map(String::as_str)
            .or_else(|| (!listed).then_some(UNKNOWN_ROLE))
    }

    fn time(&self, seconds: i64, style: u8) -> String {
        times::shown(seconds, times::TimeStyle::Written(style))
    }
}

thread_local! {
    static NAMES: RefCell<Names> = RefCell::new(Names::default());
}

pub fn within<R>(entry: &Entry, work: impl FnOnce(&InGuild<'_>) -> R) -> R {
    NAMES.with_borrow(|names| {
        work(&InGuild {
            names,
            guild: guild_of(entry),
        })
    })
}

pub fn user(id: u64) -> Option<String> {
    NAMES.with_borrow(|names| names.users.get(&id).cloned())
}

pub fn forget() {
    NAMES.take();
}

pub fn learn(found: Names) {
    NAMES.with_borrow_mut(|names| {
        names.users.extend(found.users);
        names.channels.extend(found.channels);
        names.roles.extend(found.roles);
        names.servers.extend(found.servers);
    });
}

pub async fn find(entries: impl IntoIterator<Item = &Entry>) -> Names {
    let known =
        NAMES.with_borrow(|names| names.users.len() + names.channels.len() + names.roles.len());
    if known >= LIMIT {
        forget();
    }
    let mut found = Names::default();
    let (mut users, mut channels, mut servers) = (HashSet::new(), HashSet::new(), HashSet::new());
    for entry in entries {
        if let Some(snapshot) = entry.message.as_deref().and_then(Json::parse) {
            people_in(&snapshot, &mut found.users);
        }
        NAMES.with_borrow(|names| {
            for mention in mentioned(entry) {
                match mention {
                    Mention::User(id) if !names.users.contains_key(&id) => {
                        users.insert(id);
                    }
                    Mention::Channel(id) if !names.channels.contains_key(&id) => {
                        channels.insert(id);
                    }
                    Mention::Role(id) if !names.roles.contains_key(&id) => {
                        servers.extend(guild_of(entry));
                    }
                    _ => {}
                }
            }
        });
    }
    users.retain(|id| !found.users.contains_key(id));
    found.users.extend(named(&cached(USERS, &users).await));
    if let Some(me) = current_user().filter(|_| !channels.is_empty()) {
        let mut rows = rows(CHANNELS.to_owned(), vec![listed(&channels), me.to_string()]).await;
        rows.retain(|row| sees(row, me) == Some(true));
        found.channels = named(&rows).collect();
    }
    let roles = cached(ROLES, &servers).await;
    found.servers = roles.iter().filter_map(|row| id_in(row.get(2))).collect();
    found.roles = named(&roles).collect();
    found
}

fn mentioned(entry: &Entry) -> impl Iterator<Item = Mention> {
    entry
        .changes
        .iter()
        .filter(|change| !change.removed)
        .map(|change| change.text.as_str())
        .chain([entry.content.as_str()])
        .chain(entry.message.as_deref())
        .flat_map(markup::mentions)
}

fn people_in(snapshot: &Json, found: &mut HashMap<u64, String>) {
    let mut users = items(snapshot, "mentions");
    users.extend(snapshot.get("author"));
    for user in users {
        let Some(id) = user.get("id").and_then(|id| id.unsigned()) else {
            continue;
        };
        let name = |key: &str| {
            user.get(key)
                .and_then(|value| value.text())
                .filter(|text| !text.is_empty())
        };
        if let Some(name) = name("global_name").or_else(|| name("username")) {
            found.insert(id, name);
        }
    }
}

async fn cached(query: &str, ids: &HashSet<u64>) -> Vec<Vec<Cell>> {
    if ids.is_empty() {
        return Vec::new();
    }
    rows(query.to_owned(), vec![listed(ids)]).await
}

fn listed(ids: &HashSet<u64>) -> String {
    let ids = ids.iter().map(u64::to_string).collect::<Vec<_>>();
    format!("[{}]", ids.join(","))
}

fn sees(row: &[Cell], me: u64) -> Option<bool> {
    let server = id_in(row.get(2))?;
    if server == 0 || id_in(row.get(3)) == Some(me) {
        return Some(true);
    }
    let json = |at: usize| Json::parse(&cell_text(row.get(at))?);
    let roles = json(4)?;
    let roles = match roles.kind() {
        JsonKind::Object => roles.entries().into_iter().map(|(_, role)| role).collect(),
        _ => roles.items(),
    };
    let mine = json(5)?
        .items()
        .iter()
        .filter_map(Json::unsigned)
        .collect::<Vec<_>>();
    let base = roles
        .iter()
        .filter(|role| unsigned(role, "id").is_some_and(|id| id == server || mine.contains(&id)))
        .filter_map(|role| unsigned(role, "permissions"))
        .fold(0, |all, permissions| all | permissions);
    let overwrites = items(&json(6)?, "permission_overwrites")
        .iter()
        .filter_map(|rule| {
            Some(Overwrite {
                id: unsigned(rule, "id")?,
                member: unsigned(rule, "type")? == 1,
                allow: unsigned(rule, "allow").unwrap_or_default(),
                deny: unsigned(rule, "deny").unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    Some(channel_permissions(base, server, me, &mine, &overwrites) & VIEW_CHANNEL != 0)
}

fn id_in(cell: Option<&Cell>) -> Option<u64> {
    cell_text(cell)?.parse().ok()
}

fn named(rows: &[Vec<Cell>]) -> impl Iterator<Item = (u64, String)> {
    rows.iter()
        .filter_map(|row| Some((id_in(row.first())?, cell_text(row.get(1))?)))
}
