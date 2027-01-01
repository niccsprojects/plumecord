use std::cell::RefCell;
use std::collections::HashSet;

use crate::host::hold;
use crate::json::{flag, items, text, unsigned};
use crate::presence::{Client, Clients, Dot, Look, MOST_PEOPLE, People, Sessions};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, defer, running_on, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Spec, Value, get as setting};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::tweaks::Held as Switch;
use crate::sunbird::plugin::types::Platform;
use crate::sunbird::plugin::ui::{Decorator, Glyph, GlyphArt, Piece, Rendered, decorate};
use crate::{Hook, ToJson as _, Toggle, fields, follow, is_on};
use sunbird_sdk::{Decoration, Event};

const LISTS: &str = "list";
const MESSAGES: &str = "messages";
const PROFILES: &str = "badges";
const SHOW_BOTS: &str = "showBots";
const PHONES: &str = "colorMobileIndicator";
pub const PROFILE_NAME: &str = "profile-name";
const MOST_ASKED: usize = 500;
const BOTS: &str = "SELECT k FROM users WHERE k IN (SELECT printf('%020d', value) \
    FROM json_each(?)) AND json_extract(CAST(v AS TEXT), '$.bot')";

const EVENTS: [(Hook, &str); 7] = [
    (Hook::Presence, "PRESENCE_UPDATE"),
    (Hook::Presence, "PRESENCES_REPLACE"),
    (Hook::Listed, "GUILD_CREATE"),
    (Hook::Listed, "GUILD_MEMBERS_CHUNK"),
    (Hook::Members, "GUILD_MEMBER_LIST_UPDATE"),
    (Hook::Members, "THREAD_MEMBER_LIST_UPDATE"),
    (Hook::Supplemental, "READY_SUPPLEMENTAL"),
];
const OWN: [(Hook, &str); 2] = [(Hook::Ready, "READY"), (Hook::Sessions, "SESSIONS_REPLACE")];
const STATUSES: &str = "sunbird:statuses:";
const SETTLED_MS: u32 = 1_000;
const CARD: &str = "sunbird:card/";
const OWN_CARD: u64 = 1 << 62;

const fn shape(client: Client) -> (&'static str, &'static str) {
    match client {
        Client::Desktop => (
            "Screen",
            r#"<path fill-rule="evenodd" d="M4.5 3h15A2.5 2.5 0 0 1 22 5.5v9a2.5 2.5 0 0 1-2.5 2.5H13v2h3.5v2h-9v-2H11v-2H4.5A2.5 2.5 0 0 1 2 14.5v-9A2.5 2.5 0 0 1 4.5 3zM4 5.5v9a.5.5 0 0 0 .5.5h15a.5.5 0 0 0 .5-.5v-9a.5.5 0 0 0-.5-.5h-15a.5.5 0 0 0-.5.5z"/>"#,
        ),
        Client::Web => (
            "GlobeEarth",
            r##"<g fill="none" stroke="#000" stroke-width="2"><circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/></g>"##,
        ),
        Client::Mobile => (
            "MobilePhone",
            r#"<path fill-rule="evenodd" d="M7 0h10a3 3 0 0 1 3 3v18a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3V3a3 3 0 0 1 3-3zM6.5 4.5v13h11v-13zM9 20v1.5h6V20z"/>"#,
        ),
        Client::Embedded => (
            "GameController",
            r#"<path fill-rule="evenodd" d="M7.8 4.5a6.3 6.3 0 0 0-6.1 4.9L.4 16.1a3.2 3.2 0 0 0 5.5 2.9l2.9-3h6.4l2.9 3a3.2 3.2 0 0 0 5.5-2.9l-1.3-6.7a6.3 6.3 0 0 0-6.1-4.9zM6.8 7h2.1v2.3h2.3v2.1H8.9v2.3H6.8v-2.3H4.5V9.3h2.3zM13.4 11.6a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0zM16.8 8.6a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0z"/>"#,
        ),
        Client::Vr => (
            "VrHeadset",
            r#"<path fill-rule="evenodd" d="M6 6h12a5 5 0 0 1 5 5v3a5 5 0 0 1-5 5h-1.3a3 3 0 0 1-2.4-1.2l-1.5-2a1 1 0 0 0-1.6 0l-1.5 2A3 3 0 0 1 7.3 19H6a5 5 0 0 1-5-5v-3a5 5 0 0 1 5-5zM5.5 11.5a2 2 0 1 0 4 0 2 2 0 1 0-4 0zM14.5 11.5a2 2 0 1 0 4 0 2 2 0 1 0-4 0z"/>"#,
        ),
    }
}

const fn name(client: Client) -> &'static str {
    match client {
        Client::Desktop => "PC",
        Client::Web => "Web",
        Client::Mobile => "Phone",
        Client::Embedded => "Console or game",
        Client::Vr => "VR",
    }
}

fn art(client: Client, width: Option<u8>) -> String {
    let (icon, shape) = shape(client);
    let width = width.map_or_default(|width| format!(" width=\"{width}\""));
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" data-icon="{icon}"{width} viewBox="0 0 24 24">{shape}</svg>"#
    )
}

#[derive(Default)]
struct State {
    events: Vec<Subscription>,
    own: Vec<Subscription>,
    heard: HashSet<u64>,
    reconnects: u64,
    reconnecting: bool,
    lists: Option<Decorator>,
    profiles: Option<Decorator>,
    messages: Option<Decorator>,
    phones: Option<Switch>,
    people: People,
    sessions: Sessions,
    me: Option<u64>,
    asking: bool,
    bots: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

impl State {
    fn redraw(&self, user: Option<u64>) {
        for decorator in [&self.lists, &self.profiles, &self.messages]
            .into_iter()
            .flatten()
        {
            decorator.invalidate(user);
        }
    }

    fn ask_discord(&mut self, user: u64) {
        if self.reconnecting || self.heard.contains(&user) || self.people.knows(user) {
            return;
        }
        let held = storage::get(&format!("{STATUSES}{user}")).and_then(|held| Json::parse(&held));
        if let Some(held) = held {
            self.hear(user);
            self.people.set(user, clients(&held));
        }
    }

    fn hear(&mut self, user: u64) {
        if self.heard.len() >= MOST_PEOPLE {
            self.heard.clear();
        }
        self.heard.insert(user);
    }

    fn set(&mut self, user: u64, clients: Clients) {
        self.hear(user);
        if self.people.set(user, clients) {
            self.redraw(Some(user));
        }
    }

    fn presence(&mut self, presence: &Json) {
        let user = presence.get("user");
        let id = user
            .as_ref()
            .and_then(|user| unsigned(user, "id"))
            .or_else(|| unsigned(presence, "user_id"));
        if let Some(id) = id {
            self.set(id, clients(presence));
        }
    }

    fn presences(&mut self, list: Option<Json>) {
        for presence in list.map_or_default(|list| list.items()) {
            self.presence(&presence);
        }
    }

    fn member(&mut self, member: &Json) {
        let Some(user) = member.get("user") else {
            return;
        };
        let Some(id) = unsigned(&user, "id").or_else(|| unsigned(member, "user_id")) else {
            return;
        };
        self.people.learn(id, flag(&user, "bot"));
        if let Some(presence) = member.get("presence") {
            self.set(id, clients(&presence));
        }
    }

    fn members(&mut self, update: &Json) {
        for member in listed_members(update) {
            self.member(&member);
        }
    }
}

pub fn listed_members(update: &Json) -> impl Iterator<Item = Json> {
    let changed = items(update, "ops")
        .into_iter()
        .flat_map(|change| {
            items(&change, "items")
                .into_iter()
                .chain(change.get("item"))
        })
        .filter_map(|item| item.get("member"));
    items(update, "members").into_iter().chain(changed)
}

fn clients(presence: &Json) -> Clients {
    let statuses = presence
        .get("client_status")
        .map_or_default(|statuses| statuses.entries());
    Clients::read(
        statuses
            .into_iter()
            .filter_map(|(client, status)| Some((client, status.text()?))),
    )
}

fn sessions(list: &[Json]) -> (Vec<String>, Clients) {
    let known = list
        .iter()
        .filter_map(|session| text(session, "session_id"))
        .collect();
    let statuses = list.iter().filter_map(|session| {
        Some((
            text(&session.get("client_info")?, "client")?,
            text(session, "status")?,
        ))
    });
    (known, Clients::read(statuses))
}

pub fn settings() -> Vec<Spec> {
    [
        (
            LISTS,
            "Lists",
            "Member and DM list and the Friends page",
            true,
        ),
        (PROFILES, "Profiles", "Next to the name", true),
        (MESSAGES, "Messages", "Next to the author's name", true),
        (SHOW_BOTS, "Bots", "Icons on bots too", false),
        (
            PHONES,
            "Phone on avatars",
            "Also for idle and do not disturb, in the color of the status",
            true,
        ),
    ]
    .into_iter()
    .map(|(key, title, description, on)| fields::switch(key, title, description, on))
    .collect()
}

pub fn enable() -> Result<(), String> {
    let all = Filter::default();
    let mut events = Vec::new();
    for (hook, event) in EVENTS {
        match subscribe(hook.into(), event, all) {
            Ok(subscription) => events.push(subscription),
            Err(err) if event == Event::PresenceUpdate.name() => {
                return Err(format!("this Discord version shares no statuses ({err:?})"));
            }
            Err(err) => write(
                Level::Warn,
                &format!("platform icons: {event} is not tracked: {err:?}"),
            ),
        }
    }
    STATE.with_borrow_mut(|state| {
        state.events = events;
        if state.own.is_empty() {
            state.own = follow(&OWN, "platform icons");
        }
        state.reconnecting = false;
        state.me = current_user();
    });
    Ok(())
}

pub fn sync() {
    let on = is_on(Toggle::PlatformIndicators);
    STATE.with_borrow_mut(|state| {
        if !on {
            if !state.events.is_empty() {
                *state = State {
                    own: std::mem::take(&mut state.own),
                    sessions: std::mem::take(&mut state.sessions),
                    ..State::default()
                };
            }
            return;
        }
        hold(
            &mut state.phones,
            fields::is_on(PHONES),
            "phone-status-dots",
        );
        for (hook, key, place) in [
            (Hook::Lists, LISTS, Decoration::MemberName.name()),
            (Hook::Profiles, PROFILES, PROFILE_NAME),
            (Hook::Authors, MESSAGES, Decoration::AuthorName.name()),
        ] {
            let held = match hook {
                Hook::Lists => &mut state.lists,
                Hook::Profiles => &mut state.profiles,
                _ => &mut state.messages,
            };
            if matches!(setting(key), Value::Switch(false)) {
                *held = None;
            } else if held.is_none() {
                let rank = if matches!(hook, Hook::Authors) && brief() {
                    -1
                } else {
                    1
                };
                *held = decorate(hook.into(), place, rank)
                    .inspect_err(|err| {
                        write(
                            Level::Warn,
                            &format!("platform icons: none at {place}: {err:?}"),
                        );
                    })
                    .ok();
            }
        }
        let bots = fields::is_on(SHOW_BOTS);
        if std::mem::replace(&mut state.bots, bots) != bots {
            state.redraw(None);
        }
    });
}

pub fn switched(user: u64) {
    STATE.with_borrow_mut(|state| {
        state.me = Some(user);
        state.redraw(None);
    });
}

pub fn event(tag: Hook, payload: &Payload) {
    let json = payload.json();
    STATE.with_borrow_mut(|state| match tag {
        Hook::Presence => {
            if json.get("client_status").is_some() {
                state.presence(&json);
            } else {
                state.presences(json.get("presences").or(Some(json)));
            }
        }
        Hook::Listed => state.presences(json.get("presences")),
        Hook::Members => state.members(&json),
        Hook::Supplemental => {
            if state.reconnecting {
                state.reconnects += 1;
                defer(Hook::Supplemental.into(), state.reconnects);
            }
            let Some(merged) = json.get("merged_presences") else {
                return;
            };
            state.presences(merged.get("friends"));
            for guild in items(&merged, "guilds") {
                state.presences(Some(guild));
            }
        }
        Hook::Ready => {
            let Some(user) = json.get("user").and_then(|user| unsigned(&user, "id")) else {
                return;
            };
            let session = json.get("session_id").and_then(|text| text.text());
            let (_, clients) = sessions(&items(&json, "sessions"));
            let again = state
                .sessions
                .signed_in(user, session.unwrap_or_default(), clients);
            if again && current_user() == Some(user) {
                state.people.forget_statuses();
                state.heard.clear();
                state.reconnects += 1;
                state.reconnecting = true;
                state.redraw(None);
            } else {
                state.redraw(Some(user));
            }
            state.me = state.me.or_else(current_user);
        }
        Hook::Sessions => {
            let (known, clients) = sessions(&json.items());
            if let Some(user) = state.sessions.replace(&known, clients) {
                state.redraw(Some(user));
            }
        }
        _ => {}
    });
}

pub async fn settled(reconnect: u64) {
    sleep(SETTLED_MS).await;
    STATE.with_borrow_mut(|state| {
        if state.reconnecting && state.reconnects == reconnect {
            state.reconnecting = false;
            state.redraw(None);
        }
    });
}

fn brief() -> bool {
    matches!(running_on(), Platform::Windows)
}

fn card(user: u64, shown: &[(Client, Dot)]) -> String {
    let rows = shown
        .iter()
        .map(|&(client, dot)| {
            format!(
                r#"{{"name":"{}","icon":{},"color":{},"note":"{}"}}"#,
                name(client),
                art(client, None).to_json(),
                dot.argb(),
                dot.name()
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{CARD}{{"id":"{}","owner":"{user}","rows":[{rows}]}}"#,
        user | OWN_CARD
    )
}

fn one(user: u64, clients: Clients) -> Option<Piece> {
    let shown = clients.telling();
    let &(client, dot) = shown.first()?;
    let text = shown
        .iter()
        .map(|&(client, dot)| format!("{}, {}", name(client), dot.name()))
        .collect::<Vec<_>>()
        .join("\n");
    let glyph = |art, uri| Glyph {
        art: GlyphArt::Svg(art),
        color: Some(dot.argb()),
        uri,
    };
    Some(Piece {
        text,
        color: Some(dot.argb()),
        icons: vec![
            glyph(art(client, Some(14)), None),
            glyph(String::new(), Some(card(user, &shown))),
        ],
    })
}

pub fn render(tag: Hook, user: u64) -> Option<Rendered> {
    let message = tag == Hook::Authors;
    let clients = STATE.with_borrow_mut(|state| {
        if state.me == Some(user)
            && let Some(clients) = state.sessions.of(user)
        {
            return Some(clients);
        }
        state.ask_discord(user);
        match state.people.look(user, state.bots) {
            Look::Clients(clients) => Some(clients),
            Look::Ask => {
                if !std::mem::replace(&mut state.asking, true) {
                    defer(Hook::Bots.into(), 0);
                }
                None
            }
            Look::Nothing => None,
        }
    })?;
    if message && brief() {
        return one(user, clients).map(|piece| Rendered {
            pieces: vec![piece],
            tint: None,
        });
    }
    let pieces = clients
        .shown()
        .map(|(client, dot)| Piece {
            text: name(client).to_owned(),
            color: Some(dot.argb()),
            icons: vec![Glyph {
                art: GlyphArt::Svg(art(client, message.then_some(20))),
                color: Some(dot.argb()),
                uri: None,
            }],
        })
        .collect::<Vec<_>>();
    (!pieces.is_empty()).then_some(Rendered { pieces, tint: None })
}

pub async fn ask() {
    loop {
        let asked = STATE.with_borrow_mut(|state| {
            let asked = state.people.unsure(MOST_ASKED);
            state.asking = !asked.is_empty();
            asked
        });
        if asked.is_empty() {
            return;
        }
        let bots = match sql(BOTS.to_owned(), vec![asked.to_json()]).await {
            Ok(rows) => rows
                .rows
                .iter()
                .filter_map(|row| match row.first()? {
                    Cell::Text(key) => key.parse::<u64>().ok(),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            Err(err) => {
                write(Level::Warn, &format!("platform icons: reading bots: {err}"));
                Vec::new()
            }
        };
        STATE.with_borrow_mut(|state| {
            for user in asked {
                state.people.learn(user, bots.contains(&user));
                state.redraw(Some(user));
            }
        });
    }
}
