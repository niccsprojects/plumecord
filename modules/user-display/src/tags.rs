use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::defer;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::stores::{Cell, find_message, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{
    Decorator, Glyph, GlyphArt, Piece, Rendered, current_place, decorate,
};
use crate::tag_rules::{Overwrite, Server, Tag, earned};
use crate::{Hook, Toggle, is_on};
use sunbird_sdk::Decoration;

const NO_BOTS: &str = "dontShowForBots";
const NO_APP: &str = "dontShowBotTag";
const FOLLOWED: &str = "showWebhookTagFully";
const SAY_BOT: &str = "noAppsAllowed";
const AS_TAG: &str = "sunbird:tag";
const PROFILE_NAME: &str = "profile-name";
const CLYDE: u64 = 1;
const NOBODY: &str = "0000";
const PLAIN_MESSAGE: u64 = 0;
const MOST_NOTES: usize = 5_000;
const MOST_PEOPLE: usize = 20_000;
const MOST_DRAWN: usize = 10_000;
const MOST_ASKED: usize = 200;

const ROOM: &str = "SELECT c.k, json_extract(CAST(coalesce(p.v, c.v) AS TEXT), \
    '$.permission_overwrites'), coalesce(p.k, c.k), \
    json_extract(CAST(g.v AS TEXT), '$.properties.owner_id'), \
    json_extract(CAST(g.v AS TEXT), '$.roles') \
    FROM channels c LEFT JOIN guilds g ON g.k = substr(c.k, 1, 20) \
    LEFT JOIN channels p ON json_extract(CAST(c.v AS TEXT), '$.type') BETWEEN 10 AND 12 \
    AND p.k = substr(c.k, 1, 20) || ':' || printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER)) \
    WHERE c.k LIKE '%:' || ?1 LIMIT 1";
const PEOPLE: &str = "SELECT asked.value, json_extract(CAST(m.v AS TEXT), '$.roles'), \
    json_extract(CAST(u.v AS TEXT), '$.bot') FROM json_each(?2) asked \
    LEFT JOIN members m ON m.k = ?1 || ':' || printf('%020d', asked.value) \
    LEFT JOIN users u ON u.k = printf('%020d', asked.value)";

const EVENTS: [(Hook, &str); 13] = [
    (Hook::TagNote, "MESSAGE_CREATE"),
    (Hook::TagPerson, "GUILD_MEMBER_UPDATE"),
    (Hook::TagPerson, "GUILD_MEMBERS_CHUNK"),
    (Hook::TagPerson, "GUILD_MEMBER_LIST_UPDATE"),
    (Hook::TagRole, "GUILD_ROLE_CREATE"),
    (Hook::TagRole, "GUILD_ROLE_UPDATE"),
    (Hook::TagRole, "GUILD_ROLE_DELETE"),
    (Hook::TagServer, "GUILD_CREATE"),
    (Hook::TagServer, "GUILD_UPDATE"),
    (Hook::TagRoom, "CHANNEL_CREATE"),
    (Hook::TagRoom, "CHANNEL_UPDATE"),
    (Hook::TagRoom, "CHANNEL_DELETE"),
    (Hook::TagRoom, "THREAD_CREATE"),
];

struct Keys {
    text: &'static str,
    chat: &'static str,
    lists: Option<&'static str>,
}

const fn keys(tag: Tag) -> Keys {
    let (text, chat, lists) = match tag {
        Tag::Webhook => ("webhookText", "webhookInChat", None),
        Tag::Owner => ("ownerText", "ownerInChat", Some("ownerInLists")),
        Tag::Admin => ("adminText", "adminInChat", Some("adminInLists")),
        Tag::Staff => ("staffText", "staffInChat", Some("staffInLists")),
        Tag::Mod => ("modText", "modInChat", Some("modInLists")),
        Tag::VoiceMod => ("voiceModText", "voiceModInChat", Some("voiceModInLists")),
        Tag::ChatMod => ("chatModText", "chatModInChat", Some("chatModInLists")),
    };
    Keys { text, chat, lists }
}

const fn who(tag: Tag) -> &'static str {
    match tag {
        Tag::Webhook => "Messages sent by webhooks",
        Tag::Owner => "Owns the server",
        Tag::Admin => "Has the Administrator permission",
        Tag::Staff => "Can manage the server, channels or roles",
        Tag::Mod => "Can manage messages or kick and ban people",
        Tag::VoiceMod => "Can move, mute or deafen people in voice",
        Tag::ChatMod => "Can time people out",
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Look {
    texts: [String; 7],
    chat: [bool; 7],
    lists: [bool; 7],
    tags_bots: bool,
    followed: bool,
}

impl Look {
    fn read() -> Self {
        let on = |key: &str| !matches!(setting(key), Value::Switch(false));
        let set = |key: &str| matches!(setting(key), Value::Switch(true));
        Self {
            texts: Tag::ALL.map(|tag| {
                let own = match setting(keys(tag).text) {
                    Value::Text(text) => text.trim().to_uppercase(),
                    _ => String::new(),
                };
                if own.is_empty() {
                    tag.name().to_uppercase()
                } else {
                    own
                }
            }),
            chat: Tag::ALL.map(|tag| on(keys(tag).chat)),
            lists: Tag::ALL.map(|tag| keys(tag).lists.is_some_and(on)),
            tags_bots: !set(NO_BOTS),
            followed: set(FOLLOWED),
        }
    }

    const fn skips(&self, bot: bool) -> bool {
        bot && !self.tags_bots
    }

    const fn shows(&self, tag: Tag, chat: bool) -> bool {
        let shown = if chat { &self.chat } else { &self.lists };
        shown[tag as usize]
    }
}

struct Room {
    guild: u64,
    ruled: u64,
    overwrites: Vec<Overwrite>,
}

struct Person {
    roles: Vec<u64>,
    bot: bool,
}

#[derive(Clone, Copy)]
struct Note {
    channel: u64,
    author: u64,
    bot: bool,
    webhook: bool,
    followed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Wait,
    Known(Option<Tag>),
}

#[derive(Default)]
struct State {
    look: Option<Look>,
    decorators: Vec<(Hook, Decorator)>,
    say_bot: Option<Switch>,
    no_app: Option<Switch>,
    events: Vec<Subscription>,
    rooms: HashMap<u64, Option<Room>>,
    servers: HashMap<u64, Server>,
    people: HashMap<(u64, u64), Person>,
    notes: HashMap<u64, Option<Note>>,
    drawn: HashMap<(Hook, u64), Answer>,
    open: Option<u64>,
    ask_notes: HashSet<u64>,
    ask_rooms: HashSet<u64>,
    ask_people: HashSet<(u64, u64)>,
    asking: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

impl State {
    fn forget(&mut self) {
        self.rooms.clear();
        self.servers.clear();
        self.people.clear();
        self.notes.clear();
        self.ask_notes.clear();
        self.ask_rooms.clear();
        self.ask_people.clear();
        self.refresh(|_, _| true);
    }

    fn ask(&mut self) {
        if !std::mem::replace(&mut self.asking, true) {
            defer(Hook::TagAsk.into(), 0);
        }
    }

    fn answer(&mut self, hook: Hook, id: u64) -> Answer {
        let chat = hook == Hook::TagMessages;
        let note = if chat {
            match self.notes.get(&id) {
                Some(Some(note)) => Some(*note),
                Some(None) => return Answer::Known(None),
                None => {
                    self.ask_notes.insert(id);
                    self.ask();
                    return Answer::Wait;
                }
            }
        } else {
            None
        };
        let Some(look) = &self.look else {
            return Answer::Known(None);
        };
        let user = note.map_or(id, |note| note.author);
        if let Some(note) = note {
            if note.webhook {
                let shown = (look.followed || !note.followed) && look.shows(Tag::Webhook, true);
                return Answer::Known(shown.then_some(Tag::Webhook));
            }
            if user == CLYDE || look.skips(note.bot) {
                return Answer::Known(None);
            }
        }
        let Some(channel) = note.map_or(self.open, |note| Some(note.channel)) else {
            return Answer::Known(None);
        };
        let room = match self.rooms.get(&channel) {
            Some(Some(room)) => room,
            Some(None) => return Answer::Known(None),
            None => {
                self.ask_rooms.insert(channel);
                self.ask();
                return Answer::Wait;
            }
        };
        let Some(server) = self.servers.get(&room.guild) else {
            return Answer::Known(None);
        };
        if server.owner == Some(user) {
            return Answer::Known(look.shows(Tag::Owner, chat).then_some(Tag::Owner));
        }
        let Some(person) = self.people.get(&(room.guild, user)) else {
            self.ask_people.insert((room.guild, user));
            self.ask();
            return Answer::Wait;
        };
        if look.skips(person.bot) {
            return Answer::Known(None);
        }
        let permissions = server.permissions(room.guild, user, &person.roles, &room.overwrites);
        Answer::Known(earned(permissions, |tag| look.shows(tag, chat)))
    }

    fn redraw(&self, hook: Hook, id: u64) {
        for (_, decorator) in self.decorators.iter().filter(|(held, _)| *held == hook) {
            decorator.invalidate(Some(id));
        }
    }

    fn refresh(&mut self, touches: impl Fn(&Self, (Hook, u64)) -> bool) {
        let drawn = self
            .drawn
            .iter()
            .filter(|&(&place, _)| touches(self, place))
            .map(|(&place, &answer)| (place, answer))
            .collect::<Vec<_>>();
        for ((hook, id), before) in drawn {
            let after = self.answer(hook, id);
            if after != before {
                self.drawn.remove(&(hook, id));
                self.redraw(hook, id);
            }
        }
    }

    fn refresh_waiting(&mut self) {
        self.refresh(|state, place| state.drawn.get(&place) == Some(&Answer::Wait));
    }

    fn refresh_people(&mut self, users: &HashSet<u64>) {
        if users.is_empty() {
            return;
        }
        self.refresh(|state, (hook, id)| {
            if hook == Hook::TagMessages {
                matches!(state.notes.get(&id), Some(Some(note)) if users.contains(&note.author))
            } else {
                users.contains(&id)
            }
        });
    }

    fn learn_note(&mut self, id: u64, note: Option<Note>) {
        if self.notes.len() >= MOST_NOTES {
            self.notes.clear();
        }
        self.notes.insert(id, note);
    }

    fn learn_person(&mut self, guild: u64, user: u64, person: Person) -> bool {
        if self.people.len() >= MOST_PEOPLE {
            self.people.clear();
        }
        let new = self
            .people
            .get(&(guild, user))
            .is_none_or(|known| known.roles != person.roles || known.bot != person.bot);
        self.people.insert((guild, user), person);
        new
    }

    fn member(&mut self, guild: u64, member: &Json) -> Option<u64> {
        let (user, roles) = (member.get("user")?, member.get("roles")?);
        let id = unsigned(&user, "id")?;
        let known = self.people.get(&(guild, id)).map(|known| known.bot);
        let whole = user.get("username").is_some();
        let bot = (whole || is_bot(&user)).then(|| is_bot(&user)).or(known)?;
        let person = Person {
            roles: ids(&roles),
            bot,
        };
        self.learn_person(guild, id, person).then_some(id)
    }

    fn role(&mut self, json: &Json) {
        let Some(guild) = unsigned(json, "guild_id") else {
            return;
        };
        let Some(server) = self.servers.get_mut(&guild) else {
            return;
        };
        if let Some(role) = json.get("role") {
            server.roles.extend(role_of(&role));
        } else if let Some(gone) = unsigned(json, "role_id") {
            server.roles.remove(&gone);
        }
        self.refresh(|_, _| true);
    }

    fn server(&mut self, json: &Json) {
        let Some(server) = unsigned(json, "id").and_then(|id| self.servers.get_mut(&id)) else {
            return;
        };
        let owner = unsigned(json, "owner_id").or_else(|| {
            json.get("properties")
                .and_then(|properties| unsigned(&properties, "owner_id"))
        });
        if owner.is_some() {
            server.owner = owner;
        }
        let roles = items(json, "roles");
        if !roles.is_empty() {
            server.roles = roles.iter().filter_map(role_of).collect();
        }
        self.refresh(|_, _| true);
    }

    fn room(&mut self, json: &Json) {
        let Some(id) = unsigned(json, "id") else {
            return;
        };
        if matches!(self.rooms.get(&id), Some(None)) {
            self.rooms.remove(&id);
        }
        if let Some(rules) = json.get("permission_overwrites") {
            let overwrites = overwrites(&rules);
            for room in self.rooms.values_mut().flatten() {
                if room.ruled == id {
                    room.overwrites.clone_from(&overwrites);
                }
            }
        }
        self.refresh(|_, _| true);
    }

    fn message(&mut self, json: &Json) {
        let Some(id) = unsigned(json, "id") else {
            return;
        };
        let note = note(json);
        self.learn_note(id, note);
        let (Some(note), Some(guild), Some(roles)) = (
            note.filter(|note| !note.webhook),
            unsigned(json, "guild_id").filter(|guild| self.servers.contains_key(guild)),
            json.get("member").and_then(|member| member.get("roles")),
        ) else {
            return;
        };
        let person = Person {
            roles: ids(&roles),
            bot: note.bot,
        };
        if self.learn_person(guild, note.author, person) {
            self.refresh_people(&HashSet::from([note.author]));
        }
    }
}

fn unsigned(json: &Json, key: &str) -> Option<u64> {
    json.get(key)?.unsigned()
}

fn items(json: &Json, key: &str) -> Vec<Json> {
    json.get(key).map_or_default(|list| list.items())
}

fn ids(list: &Json) -> Vec<u64> {
    list.items().iter().filter_map(Json::unsigned).collect()
}

fn is_bot(user: &Json) -> bool {
    user.get("bot").and_then(|bot| bot.boolean()) == Some(true)
}

fn role_of(role: &Json) -> Option<(u64, u64)> {
    Some((unsigned(role, "id")?, unsigned(role, "permissions")?))
}

fn overwrites(rules: &Json) -> Vec<Overwrite> {
    rules
        .items()
        .iter()
        .filter_map(|rule| {
            Some(Overwrite {
                id: unsigned(rule, "id")?,
                member: unsigned(rule, "type")? == 1,
                allow: unsigned(rule, "allow").unwrap_or_default(),
                deny: unsigned(rule, "deny").unwrap_or_default(),
            })
        })
        .collect()
}

fn note(message: &Json) -> Option<Note> {
    let author = message.get("author")?;
    let text = |json: &Json, key: &str| json.get(key).and_then(|text| text.text());
    let id = unsigned(&author, "id")?;
    let webhook = unsigned(message, "webhook_id").is_some_and(|webhook| {
        text(&author, "discriminator").map_or_else(
            || webhook == id && message.get("application_id").is_none(),
            |number| number == NOBODY,
        )
    });
    Some(Note {
        channel: unsigned(message, "channel_id")?,
        author: id,
        bot: is_bot(&author),
        webhook,
        followed: unsigned(message, "type") == Some(PLAIN_MESSAGE)
            && message
                .get("message_reference")
                .is_some_and(|reference| !reference.entries().is_empty()),
    })
}

fn parsed(row: &[Cell], at: usize) -> Option<Json> {
    match row.get(at)? {
        Cell::Text(text) => Json::parse(text),
        _ => None,
    }
}

fn number(row: &[Cell], at: usize) -> Option<u64> {
    match row.get(at)? {
        Cell::Text(text) => text.parse().ok(),
        Cell::Integer(number) => u64::try_from(*number).ok(),
        _ => None,
    }
}

fn placed(key: &str) -> Option<(u64, u64)> {
    let (guild, channel) = key.split_once(':')?;
    Some((guild.parse().ok()?, channel.parse().ok()?))
}

fn room(row: &[Cell]) -> Option<(Room, Server)> {
    let (Cell::Text(own), Cell::Text(ruled)) = (row.first()?, row.get(2)?) else {
        return None;
    };
    let (guild, _) = placed(own).filter(|&(guild, _)| guild != 0)?;
    let (_, ruled) = placed(ruled)?;
    let roles = parsed(row, 4)?;
    let entries = roles.entries();
    let roles = if entries.is_empty() {
        roles.items()
    } else {
        entries.into_iter().map(|(_, role)| role).collect()
    };
    Some((
        Room {
            guild,
            ruled,
            overwrites: parsed(row, 1).as_ref().map_or_default(overwrites),
        },
        Server {
            owner: number(row, 3),
            roles: roles.iter().filter_map(role_of).collect(),
        },
    ))
}

async fn read(query: &str, args: Vec<String>) -> Vec<Vec<Cell>> {
    sql(query.to_owned(), args)
        .await
        .inspect_err(|err| write(Level::Warn, &format!("user tags: reading the cache: {err}")))
        .map_or_default(|rows| rows.rows)
}

async fn load_notes(asked: Vec<u64>) {
    for id in asked {
        let known = find_message(id)
            .await
            .and_then(|message| note(&message.json()));
        STATE.with_borrow_mut(|state| {
            if !state.notes.contains_key(&id) {
                state.learn_note(id, known);
            }
        });
    }
}

async fn load_rooms(asked: Vec<u64>) {
    for channel in asked {
        let rows = read(ROOM, vec![format!("{channel:020}")]).await;
        let found = rows.first().and_then(|row| room(row));
        STATE.with_borrow_mut(|state| {
            let room = found.map(|(room, server)| {
                state.servers.entry(room.guild).or_insert(server);
                room
            });
            state.rooms.insert(channel, room);
        });
    }
}

async fn load_people(asked: Vec<(u64, u64)>) {
    let mut servers = HashMap::<u64, Vec<u64>>::new();
    for (guild, user) in asked {
        servers.entry(guild).or_default().push(user);
    }
    for (guild, users) in servers {
        let list = users
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let rows = read(PEOPLE, vec![format!("{guild:020}"), format!("[{list}]")]).await;
        STATE.with_borrow_mut(|state| {
            for user in users {
                if state.people.contains_key(&(guild, user)) {
                    continue;
                }
                let row = rows.iter().find(|row| number(row, 0) == Some(user));
                let person = Person {
                    roles: row
                        .and_then(|row| parsed(row, 1))
                        .as_ref()
                        .map_or_default(ids),
                    bot: row.and_then(|row| number(row, 2)) == Some(1),
                };
                state.learn_person(guild, user, person);
            }
        });
    }
}

pub async fn ask() {
    loop {
        let (notes, rooms, people) = STATE.with_borrow_mut(|state| {
            let notes = state.ask_notes.iter().copied().take(MOST_ASKED).collect();
            let people = state.ask_people.iter().copied().take(MOST_ASKED).collect();
            let asked: (Vec<u64>, Vec<u64>, Vec<(u64, u64)>) =
                (notes, state.ask_rooms.drain().collect(), people);
            state.ask_notes.retain(|id| !asked.0.contains(id));
            state.ask_people.retain(|person| !asked.2.contains(person));
            state.asking = !(asked.0.is_empty() && asked.1.is_empty() && asked.2.is_empty());
            asked
        });
        if notes.is_empty() && rooms.is_empty() && people.is_empty() {
            return;
        }
        load_notes(notes).await;
        load_rooms(rooms).await;
        load_people(people).await;
        STATE.with_borrow_mut(State::refresh_waiting);
    }
}

pub fn settings() -> Vec<Spec> {
    let switch = |key: &str, title: String, description: Option<&str>, default| Spec {
        key: key.to_owned(),
        title,
        description: description.map(str::to_owned),
        kind: Kind::Switch(SwitchSpec {
            default,
            holds: None,
        }),
    };
    let mut specs = vec![
        switch(
            NO_BOTS,
            "No tags on bots".to_owned(),
            Some("Webhooks keep theirs"),
            false,
        ),
        switch(
            NO_APP,
            "Hide the APP tag".to_owned(),
            Some("Bots show only the tags from here"),
            false,
        ),
        switch(
            FOLLOWED,
            "Webhook tag in followed channels".to_owned(),
            Some("Also on announcements from other servers"),
            false,
        ),
        switch(
            SAY_BOT,
            "BOT instead of APP".to_owned(),
            Some("Discord's own tag on apps says BOT again"),
            false,
        ),
    ];
    for tag in Tag::ALL {
        let (name, keys) = (tag.name(), keys(tag));
        specs.push(Spec {
            key: keys.text.to_owned(),
            title: format!("{name} tag"),
            description: Some(who(tag).to_owned()),
            kind: Kind::Text(name.to_owned()),
        });
        specs.push(switch(keys.chat, format!("{name} in messages"), None, true));
        if let Some(key) = keys.lists {
            let title = format!("{name} in member list and profiles");
            specs.push(switch(key, title, None, true));
        }
    }
    specs
}

pub fn enable() -> Result<Switch, String> {
    let tags = take("user-tags").map_err(|err| {
        format!(
            "the tags beside names were not found in this Discord build ({})",
            err.name()
        )
    })?;
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let events = EVENTS
        .into_iter()
        .filter_map(|(hook, event)| {
            subscribe(hook.into(), event, all)
                .inspect_err(|err| {
                    write(
                        Level::Warn,
                        &format!("user tags: {event} is not tracked: {err:?}"),
                    );
                })
                .ok()
        })
        .collect();
    let decorators = [
        (Hook::TagMessages, Decoration::MessageHeader.name()),
        (Hook::TagLists, Decoration::MemberName.name()),
        (Hook::TagProfiles, PROFILE_NAME),
    ]
    .into_iter()
    .filter_map(|(hook, place)| {
        decorate(hook.into(), place, 0)
            .inspect_err(|err| {
                write(Level::Warn, &format!("user tags: none at {place}: {err:?}"));
            })
            .ok()
            .map(|decorator| (hook, decorator))
    })
    .collect();
    STATE.with_borrow_mut(|state| {
        state.events = events;
        state.decorators = decorators;
    });
    Ok(tags)
}

fn hold(held: &mut Option<Switch>, key: &str, tweak: &str) {
    let wanted = matches!(setting(key), Value::Switch(true));
    if wanted != held.is_some() {
        *held = wanted
            .then(|| {
                take(tweak)
                    .inspect_err(|err| {
                        write(Level::Warn, &format!("user tags: no {tweak}: {err:?}"));
                    })
                    .ok()
            })
            .flatten();
    }
}

pub fn sync() {
    let on = is_on(Toggle::MoreUserTags);
    STATE.with_borrow_mut(|state| {
        if !on {
            if state.look.is_some() {
                *state = State::default();
            }
            return;
        }
        let look = Look::read();
        if state.look.as_ref() != Some(&look) {
            state.look = Some(look);
            let drawn = std::mem::take(&mut state.drawn);
            for (hook, id) in drawn.into_keys() {
                state.redraw(hook, id);
            }
        }
        hold(&mut state.say_bot, SAY_BOT, "bot-tag");
        hold(&mut state.no_app, NO_APP, "no-app-tag");
    });
}

pub fn switched() {
    STATE.with_borrow_mut(State::forget);
}

pub fn event(tag: Hook, payload: &Payload) {
    let json = payload.json();
    STATE.with_borrow_mut(|state| match tag {
        Hook::TagNote => state.message(&json),
        Hook::TagRole => state.role(&json),
        Hook::TagServer => state.server(&json),
        Hook::TagRoom => state.room(&json),
        _ => {
            let Some(guild) =
                unsigned(&json, "guild_id").filter(|guild| state.servers.contains_key(guild))
            else {
                return;
            };
            let mut changed = HashSet::new();
            changed.extend(state.member(guild, &json));
            for member in items(&json, "members") {
                changed.extend(state.member(guild, &member));
            }
            for change in items(&json, "ops") {
                let listed = items(&change, "items")
                    .into_iter()
                    .chain(change.get("item"));
                for member in listed.filter_map(|item| item.get("member")) {
                    changed.extend(state.member(guild, &member));
                }
            }
            state.refresh_people(&changed);
        }
    });
}

pub fn render(tag: Hook, id: u64) -> Option<Rendered> {
    let place = (tag != Hook::TagMessages).then(current_place);
    STATE.with_borrow_mut(|state| {
        if let Some(place) = place {
            state.open = place.channel;
        }
        let answer = state.answer(tag, id);
        if state.drawn.len() >= MOST_DRAWN {
            state.drawn.clear();
        }
        state.drawn.insert((tag, id), answer);
        let Answer::Known(Some(tag)) = answer else {
            return None;
        };
        Some(Rendered {
            pieces: vec![Piece {
                text: state.look.as_ref()?.texts[tag as usize].clone(),
                color: None,
                icons: vec![Glyph {
                    art: GlyphArt::Svg(String::new()),
                    color: None,
                    uri: Some(AS_TAG.to_owned()),
                }],
            }],
            tint: None,
        })
    })
}
