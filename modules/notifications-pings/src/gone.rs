use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::sunbird::plugin::discord::{
    Endpoint, Interceptor, Method, Pattern, Request, Route, observe,
};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, now, sleep};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{PictureShape, notify, notify_picture};
use crate::{FromJson as _, Hook, ToJson as _, group_chats, lost_roles, relationships};

const SAVED: &str = "relationships:";
const LEAVING: [&str; 3] = [
    "/users/@me/relationships/",
    "/users/@me/guilds/",
    "/channels/",
];
const LOOKS: [u32; 3] = [5_000, 15_000, 40_000];
const OWN_FOR: u64 = 120_000;
const LIVE_FOR: u64 = 120_000;
const MOST_BANNERS: usize = 3;
const NAMED: usize = 3;
const FRIEND: u64 = 1;
const BLOCKED: u64 = 2;
const INCOMING: u64 = 3;
const OUTGOING: u64 = 4;
const GROUP: u64 = 3;
const SERVERS: &str = "SELECT json_extract(CAST(v AS TEXT), '$.id'), NULL, NULL \
    FROM meta WHERE k = 'me' UNION ALL SELECT k, \
    json_extract(CAST(v AS TEXT), '$.properties.name'), \
    json_extract(CAST(v AS TEXT), '$.properties.icon') FROM guilds";
const AVATAR: &str = "SELECT json_extract(CAST(v AS TEXT), '$.avatar') FROM users WHERE k = ?";

pub const STICKY: &str = "notices";
const OFFLINE: &str = "offlineRemovals";
const SWITCHES: [(&str, &str, &str, bool); 7] = [
    (
        "friends",
        "Friends",
        "When someone is no longer your friend",
        true,
    ),
    (
        "friendRequestCancels",
        "Friend requests",
        "When a request you got is taken back",
        true,
    ),
    ("servers", "Servers", "When you are no longer in one", true),
    ("groups", "Groups", "When you are no longer in one", true),
    (
        lost_roles::ROLES,
        "Roles",
        "When a role is taken from you",
        true,
    ),
    (
        OFFLINE,
        "What happened while Discord was closed",
        "Compares with the last time, right after Discord starts",
        true,
    ),
    (
        STICKY,
        "Keep the banner open",
        "It stays until you close it",
        false,
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sort {
    Friend,
    Request,
    Server,
    Group,
}

impl Sort {
    const ALL: [Self; 4] = [Self::Friend, Self::Request, Self::Server, Self::Group];

    const fn key(self) -> &'static str {
        match self {
            Self::Friend => "friends",
            Self::Request => "friendRequestCancels",
            Self::Server => "servers",
            Self::Group => "groups",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Friend => "No longer friends",
            Self::Request => "Friend request gone",
            Self::Server => "No longer in a server",
            Self::Group => "No longer in a group",
        }
    }

    fn body(self, names: &str) -> String {
        match self {
            Self::Friend => format!("You are no longer friends with {names}"),
            Self::Request => format!("The friend request from {names} is gone"),
            Self::Server | Self::Group => format!("You are no longer in {names}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Entry {
    id: u64,
    name: String,
    icon: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Known {
    friends: Vec<Entry>,
    requests: Vec<Entry>,
    servers: Vec<Entry>,
    groups: Vec<Entry>,
}

impl Known {
    const fn list(&self, sort: Sort) -> &Vec<Entry> {
        match sort {
            Sort::Friend => &self.friends,
            Sort::Request => &self.requests,
            Sort::Server => &self.servers,
            Sort::Group => &self.groups,
        }
    }

    const fn list_mut(&mut self, sort: Sort) -> &mut Vec<Entry> {
        match sort {
            Sort::Friend => &mut self.friends,
            Sort::Request => &mut self.requests,
            Sort::Server => &mut self.servers,
            Sort::Group => &mut self.groups,
        }
    }

    fn forget(&mut self, id: u64) {
        for sort in Sort::ALL {
            self.list_mut(sort).retain(|entry| entry.id != id);
        }
    }
}

struct Seen {
    known: Known,
    kinds: BTreeMap<u64, u64>,
}

struct Lost {
    sort: Sort,
    entry: Entry,
    live: bool,
}

#[derive(Default)]
struct Doubts {
    missing: BTreeMap<(Sort, u64), u64>,
    present: BTreeSet<u64>,
    own: BTreeMap<u64, u64>,
}

pub struct Hooks {
    _events: Vec<Subscription>,
    _own: Vec<Interceptor>,
}

thread_local! {
    static DOUBTS: RefCell<Doubts> = RefCell::default();
    static STEP: Cell<usize> = const { Cell::new(0) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static ACCOUNT: Cell<Option<u64>> = const { Cell::new(None) };
}

pub fn settings() -> Vec<Spec> {
    SWITCHES
        .iter()
        .map(|&(key, title, description, default)| Spec {
            key: key.to_owned(),
            title: title.to_owned(),
            description: Some(description.to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default,
                holds: None,
            }),
        })
        .collect()
}

pub fn switch(key: &str) -> bool {
    matches!(setting(key), Value::Switch(true))
}

fn saved_key(account: u64) -> String {
    format!("{SAVED}{account}")
}

fn saved(account: u64) -> Option<Known> {
    storage::get(&saved_key(account)).and_then(|json| Known::parse(&json))
}

fn save(account: u64, known: &Known) {
    if storage::set(&saved_key(account), &known.to_json()).is_err() {
        write(
            Level::Warn,
            "relationships: the lists could not be saved, so the next start can't compare",
        );
    }
}

pub fn hooks() -> Result<Hooks, String> {
    let refused = |_| "this Discord build does not say when somebody removes you".to_owned();
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let mut events = relationships::follow(Hook::Person.into()).map_err(refused)?;
    for (hook, event) in [
        (Hook::ServerGone, "GUILD_DELETE"),
        (Hook::ServerHere, "GUILD_CREATE"),
        (Hook::GroupGone, "CHANNEL_DELETE"),
        (Hook::GroupHere, "CHANNEL_CREATE"),
        (Hook::Roles, "GUILD_MEMBER_UPDATE"),
    ] {
        events.push(subscribe(hook.into(), event, all).map_err(refused)?);
    }
    let own = LEAVING
        .iter()
        .map(|&prefix| {
            observe(
                Hook::Own.into(),
                &Route {
                    method: Some(Method::Delete),
                    endpoint: Endpoint::Path(Pattern {
                        prefix: prefix.to_owned(),
                        suffix: None,
                    }),
                },
            )
        })
        .collect();
    Ok(Hooks {
        _events: events,
        _own: own,
    })
}

pub fn forget_all() {
    DOUBTS.take();
    for key in storage::keys() {
        if key.starts_with(SAVED) {
            storage::delete(&key);
        }
    }
}

pub fn switched() {
    DOUBTS.take();
}

fn removed_id(path: &str) -> Option<u64> {
    let path = path.split('?').next()?;
    LEAVING
        .iter()
        .find_map(|prefix| path.strip_prefix(prefix)?.parse().ok())
}

pub fn own_request(request: &Request, status: u16) {
    if !(200..300).contains(&status) {
        return;
    }
    let Some(id) = removed_id(&request.path) else {
        return;
    };
    DOUBTS.with_borrow_mut(|doubts| doubts.own.insert(id, now().saturating_add(OWN_FOR)));
    let Some(account) = current_user() else {
        return;
    };
    if let Some(mut known) = saved(account) {
        known.forget(id);
        save(account, &known);
    }
}

pub fn told(hook: Hook, payload: &Payload) -> bool {
    let json = payload.json();
    let id = || json.get("id")?.unsigned();
    let doubt = |sorts: &[Sort], id: u64| {
        DOUBTS.with_borrow_mut(|doubts| {
            for &sort in sorts {
                doubts
                    .missing
                    .insert((sort, id), now().saturating_add(LIVE_FOR));
            }
        });
    };
    match hook {
        Hook::Person => match payload.event().as_str() {
            "READY" => {
                let account = json.get("user").and_then(|user| user.get("id")?.unsigned());
                if account.is_none() || account != current_user() {
                    return false;
                }
                let servers = json.get("guilds").map(|list| list.items());
                DOUBTS.with_borrow_mut(|doubts| {
                    doubts.present = servers
                        .iter()
                        .flatten()
                        .filter_map(|server| server.get("id")?.unsigned())
                        .collect();
                });
                true
            }
            "RELATIONSHIP_REMOVE" => {
                if let Some(id) = id() {
                    doubt(&[Sort::Friend, Sort::Request], id);
                }
                true
            }
            _ => true,
        },
        Hook::ServerGone => {
            let Some(id) = id() else {
                return false;
            };
            let outage = json.get("unavailable").and_then(|flag| flag.boolean()) == Some(true);
            DOUBTS.with_borrow_mut(|doubts| {
                if outage {
                    doubts.present.insert(id);
                } else {
                    doubts.present.remove(&id);
                }
            });
            if !outage {
                doubt(&[Sort::Server], id);
            }
            !outage
        }
        Hook::ServerHere => {
            if let Some(id) = id() {
                DOUBTS.with_borrow_mut(|doubts| doubts.present.insert(id));
            }
            true
        }
        Hook::GroupGone | Hook::GroupHere => {
            if json.get("type").and_then(|kind| kind.unsigned()) != Some(GROUP) {
                return false;
            }
            if hook == Hook::GroupGone
                && let Some(id) = id()
            {
                doubt(&[Sort::Group], id);
            }
            true
        }
        Hook::Own | Hook::Roles => false,
    }
}

pub async fn watch(on: fn() -> bool) {
    STEP.set(0);
    if RUNNING.replace(true) {
        return;
    }
    while let Some(&pause) = LOOKS.get(STEP.get()) {
        STEP.set(STEP.get() + 1);
        sleep(pause).await;
        if !on() {
            break;
        }
        if let Some(account) = current_user() {
            look(account, on).await;
        }
    }
    RUNNING.set(false);
}

async fn read(account: u64) -> Result<Seen, String> {
    let people = relationships::stored().await?;
    let groups = group_chats::with(None).await?;
    let found = sql(SERVERS.to_owned(), Vec::new()).await?.rows;
    let text = |row: &[Field], at: usize| match row.get(at) {
        Some(Field::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let mut rows = found.iter();
    let owner = rows.next().and_then(|row| text(row, 0)?.parse().ok());
    if owner != Some(account) || current_user() != Some(account) {
        return Err("the lists belong to another account".to_owned());
    }
    let listed = |kind: u64| {
        people
            .iter()
            .filter(|one| one.kind == kind)
            .map(|one| Entry {
                id: one.user,
                name: one
                    .username
                    .clone()
                    .unwrap_or_else(|| "an unknown person".to_owned()),
                icon: None,
            })
            .collect()
    };
    Ok(Seen {
        known: Known {
            friends: listed(FRIEND),
            requests: listed(INCOMING),
            servers: rows
                .filter_map(|row| {
                    Some(Entry {
                        id: text(row, 0)?.parse().ok()?,
                        name: text(row, 1).unwrap_or_else(|| "a server".to_owned()),
                        icon: text(row, 2),
                    })
                })
                .collect(),
            groups: groups
                .into_iter()
                .map(|group| Entry {
                    id: group.id,
                    name: group.name,
                    icon: group.icon,
                })
                .collect(),
        },
        kinds: people.iter().map(|one| (one.user, one.kind)).collect(),
    })
}

fn excused(sort: Sort, kind: Option<u64>) -> bool {
    match sort {
        Sort::Friend => kind == Some(BLOCKED),
        Sort::Request => matches!(kind, Some(FRIEND | BLOCKED | OUTGOING)),
        Sort::Server | Sort::Group => false,
    }
}

fn compare(before: &Known, seen: &mut Seen, doubts: &mut Doubts, at: u64) -> Vec<Lost> {
    doubts.own.retain(|_, until| *until > at);
    for &id in doubts.own.keys() {
        seen.known.forget(id);
    }
    let mut lost = Vec::new();
    for sort in Sort::ALL {
        let here = seen
            .known
            .list(sort)
            .iter()
            .map(|entry| entry.id)
            .collect::<BTreeSet<_>>();
        doubts
            .missing
            .retain(|&(of, id), until| of != sort || *until > at || !here.contains(&id));
        let cleared = here.is_empty() && before.list(sort).len() > 1;
        for entry in before.list(sort) {
            if here.contains(&entry.id)
                || doubts.own.contains_key(&entry.id)
                || excused(sort, seen.kinds.get(&entry.id).copied())
            {
                continue;
            }
            let out = sort == Sort::Server && doubts.present.contains(&entry.id);
            let doubted = doubts.missing.get(&(sort, entry.id)).copied();
            match doubted {
                Some(until) if !out && (until > 0 || !cleared) => {
                    doubts.missing.remove(&(sort, entry.id));
                    lost.push(Lost {
                        sort,
                        entry: entry.clone(),
                        live: until > 0,
                    });
                }
                _ => {
                    if doubted.is_none() && !out && !cleared {
                        doubts.missing.insert((sort, entry.id), 0);
                    }
                    seen.known.list_mut(sort).push(entry.clone());
                }
            }
        }
    }
    lost
}

async fn look(account: u64, on: fn() -> bool) {
    let mut seen = match read(account).await {
        Ok(seen) => seen,
        Err(err) => {
            write(Level::Debug, &format!("relationships: not read ({err})"));
            return;
        }
    };
    if !on() {
        return;
    }
    if ACCOUNT.replace(Some(account)) != Some(account) {
        write(
            Level::Info,
            &format!(
                "relationships: comparing {} friends, {} requests, {} servers and {} groups",
                seen.known.friends.len(),
                seen.known.requests.len(),
                seen.known.servers.len(),
                seen.known.groups.len()
            ),
        );
    }
    let Some(before) = saved(account) else {
        save(account, &seen.known);
        return;
    };
    let lost = DOUBTS.with_borrow_mut(|doubts| compare(&before, &mut seen, doubts, now()));
    if seen.known != before {
        save(account, &seen.known);
    }
    if !lost.is_empty() {
        tell(&lost).await;
    }
}

async fn picture(lost: &Lost) -> Option<(String, PictureShape)> {
    let id = lost.entry.id;
    let (path, icon, shape) = match lost.sort {
        Sort::Friend | Sort::Request => {
            let found = sql(AVATAR.to_owned(), vec![format!("{id:020}")])
                .await
                .ok()?;
            let Some(Field::Text(avatar)) = found.rows.into_iter().next()?.into_iter().next()
            else {
                return None;
            };
            ("avatars", avatar, PictureShape::Circle)
        }
        Sort::Server => ("icons", lost.entry.icon.clone()?, PictureShape::Square),
        Sort::Group => (
            "channel-icons",
            lost.entry.icon.clone()?,
            PictureShape::Circle,
        ),
    };
    Some((
        format!("https://cdn.discordapp.com/{path}/{id}/{icon}.png?size=80"),
        shape,
    ))
}

async fn tell(lost: &[Lost]) {
    let sticky = switch(STICKY);
    let offline = switch(OFFLINE);
    for sort in Sort::ALL {
        if !switch(sort.key()) {
            continue;
        }
        let of = lost
            .iter()
            .filter(|lost| lost.sort == sort && (lost.live || offline))
            .collect::<Vec<_>>();
        if of.is_empty() {
            continue;
        }
        write(
            Level::Info,
            &format!("relationships: told about {} {}", of.len(), sort.key()),
        );
        if of.len() > MOST_BANNERS {
            let names = of[..NAMED]
                .iter()
                .map(|lost| lost.entry.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let body = sort.body(&format!("{names} and {} more", of.len() - NAMED));
            notify(sort.title(), Some(&body), sticky);
            continue;
        }
        for lost in of {
            let body = sort.body(&lost.entry.name);
            let link = match sort {
                Sort::Friend | Sort::Request => {
                    format!("#https://discord.com/users/{}", lost.entry.id)
                }
                Sort::Server | Sort::Group => String::new(),
            };
            match (picture(lost).await, link.is_empty()) {
                (None, true) => notify(sort.title(), Some(&body), sticky),
                (picture, _) => {
                    let (url, shape) =
                        picture.unwrap_or_else(|| (String::new(), PictureShape::Circle));
                    notify_picture(
                        sort.title(),
                        Some(&body),
                        sticky,
                        &format!("{url}{link}"),
                        shape,
                    );
                }
            }
        }
    }
}
