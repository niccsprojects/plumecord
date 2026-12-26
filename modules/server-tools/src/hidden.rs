use std::cell::{Cell, RefCell};

use plumecord_sdk::avatar;

use crate::parts::{self, mark};
use crate::sunbird::plugin::gateway::{Filter, Subscription, subscribe};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, ButtonStyle, Component, Image, MenuTarget, MessageAction, Mounted, Node, Space,
    TextStyle, add_menu_action, mount, toast,
};
use crate::{Hook, fields, rows, times};

const FILTER: &str = "channelFilter";
const LOOK: &str = "hiddenLook";
const AWAY: &str = "hiddenChannelsAway";
const OBFUSCATED: i64 = 1 << 17;
const VOICE: [i64; 2] = [2, 13];
const FACE: u32 = 24;
const MOST_FACES: usize = 9;
const NO_ACCESS: &str = "No Access";
const NO_LIST: &str = "the channel list was not found in this Discord version";
const NO_MENU: &str = "the menu on a server was not found in this Discord version";

const CHANNEL: &str = "SELECT \
    CAST(substr(k, 1, 20) AS INTEGER), \
    json_extract(c, '$.type'), \
    coalesce(json_extract(c, '$.flags'), 0), \
    json_extract(c, '$.name'), \
    ((CAST(substr(k, 22) AS INTEGER) >> 22) + 1420070400000) / 1000, \
    json_extract(p, '$.name'), \
    coalesce(json_extract(p, '$.flags'), 0), \
    ((CAST(json_extract(c, '$.last_message_id') AS INTEGER) >> 22) + 1420070400000) / 1000, \
    EXISTS (SELECT 1 FROM guilds g, json_each(CAST(g.v AS TEXT), '$.roles') r, \
        json_each(c, '$.permission_overwrites') o WHERE g.k = substr(channel.k, 1, 20) \
        AND json_extract(r.value, '$.tags.subscription_listing_id') IS NOT NULL \
        AND CAST(json_extract(o.value, '$.id') AS INTEGER) = \
            CAST(json_extract(r.value, '$.id') AS INTEGER) \
        AND CAST(json_extract(o.value, '$.allow') AS INTEGER) & 1024) \
    FROM (SELECT k, CAST(v AS TEXT) AS c, (SELECT CAST(v AS TEXT) FROM channels \
        WHERE k = substr(own.k, 1, 21) || substr('00000000000000000000' || \
            json_extract(CAST(own.v AS TEXT), '$.parent_id'), -20)) AS p \
        FROM channels own WHERE own.k GLOB '*:' || ?) channel LIMIT 1";

const PEOPLE: &str = "SELECT CAST(u.k AS INTEGER), \
    coalesce(nullif(json_extract(CAST(m.v AS TEXT), '$.nick'), ''), \
        json_extract(CAST(u.v AS TEXT), '$.global_name'), \
        json_extract(CAST(u.v AS TEXT), '$.username')), \
    json_extract(CAST(u.v AS TEXT), '$.avatar') \
    FROM users u LEFT JOIN members m ON m.k = ?2 || ':' || u.k \
    WHERE u.k IN (SELECT printf('%020d', value) FROM json_each(?1))";

pub struct Hooks {
    list: RefCell<Option<(String, Switch)>>,
    _press: Action,
    _rows: [Action; 2],
    _voice: Option<Subscription>,
}

struct Channel {
    guild: u64,
    kind: i64,
    name: Option<String>,
    created: Option<i64>,
    last: Option<i64>,
    category: Option<String>,
    paid: bool,
}

struct Open {
    _page: Mounted,
    card: Node,
    channel: u64,
    guild: u64,
    people: Option<(Vec<u64>, Option<Node>)>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static PUT_AWAY: RefCell<Vec<(u64, Switch)>> = const { RefCell::new(Vec::new()) };
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

pub fn settings() -> [Spec; 2] {
    [
        fields::select(
            FILTER,
            "Which channels",
            "",
            &[
                ("all", "All hidden channels"),
                ("voice", "Only voice and stage channels"),
                ("connected", "Only voice channels with people in them"),
            ],
        ),
        fields::select(
            LOOK,
            "Mark",
            "",
            &[
                ("lock", "Lock in place of the channel's icon"),
                ("eye", "Crossed-out eye on the right"),
            ],
        ),
    ]
}

fn wanted() -> String {
    let kind = match fields::text_of(FILTER).as_str() {
        "voice" => "voice",
        "connected" => "connected",
        _ => "all",
    };
    let eye = if fields::text_of(LOOK) == "eye" {
        "-eye"
    } else {
        ""
    };
    format!(
        "hidden-channels-{}-{kind}{eye}",
        u32::from(Hook::HiddenPress)
    )
}

fn put_away(server: u64) -> Option<(u64, Switch)> {
    Some((
        server,
        take(&format!("hidden-channels-away-{server}")).ok()?,
    ))
}

fn saved() -> Vec<u64> {
    storage::get(AWAY)
        .and_then(|text| Json::parse(&text)?.text())
        .unwrap_or_default()
        .split(',')
        .filter_map(|server| server.parse().ok())
        .collect()
}

fn save() {
    let servers = PUT_AWAY.with_borrow(|away| {
        away.iter()
            .map(|(server, _)| server.to_string())
            .collect::<Vec<_>>()
            .join(",")
    });
    if servers.is_empty() {
        storage::delete(AWAY);
    } else if storage::set(AWAY, &format!("\"{servers}\"")).is_err() {
        write(Level::Warn, "hidden channels: the servers were not saved");
    }
}

fn is_away(server: u64) -> bool {
    PUT_AWAY.with_borrow(|away| away.iter().any(|(held, _)| *held == server))
}

fn menu_row(hook: Hook, tick: &str) -> Result<Action, String> {
    rows::menu(hook, MenuTarget::Guild, "Show Hidden Channels", tick)
        .map_err(|_| NO_MENU.to_owned())
}

pub fn hooks() -> Result<Hooks, String> {
    let press = MessageAction {
        conditional: false,
        ..rows::row(NO_ACCESS, None)
    };
    let press = add_menu_action(Hook::HiddenPress.into(), MenuTarget::Channel, &press)
        .map_err(|_| NO_LIST.to_owned())?;
    let rows = [
        menu_row(Hook::HiddenAway, "Ticked")?,
        menu_row(Hook::HiddenBack, "Unticked")?,
    ];
    let voice = subscribe(
        Hook::HiddenVoice.into(),
        "VOICE_STATE_UPDATE",
        Filter::default(),
    )
    .inspect_err(|err| {
        write(
            Level::Info,
            &format!(
                "hidden channels: an open page keeps its people ({})",
                err.name()
            ),
        );
    })
    .ok();
    PUT_AWAY.set(saved().into_iter().filter_map(put_away).collect());
    let hooks = Hooks {
        list: RefCell::new(None),
        _press: press,
        _rows: rows,
        _voice: voice,
    };
    hooks.apply()?;
    Ok(hooks)
}

impl Hooks {
    pub fn apply(&self) -> Result<(), String> {
        let wanted = wanted();
        let mut list = self.list.borrow_mut();
        if list.as_ref().is_none_or(|(held, _)| *held != wanted) {
            let switch = take(&wanted).map_err(|_| NO_LIST.to_owned())?;
            *list = Some((wanted, switch));
        }
        Ok(())
    }
}

fn ask() -> u32 {
    let asked = ASKED.get().wrapping_add(1);
    ASKED.set(asked);
    asked
}

pub fn close() {
    ask();
    OPEN.take();
}

pub fn forget() {
    close();
    PUT_AWAY.take();
}

pub fn row_shown(hook: Hook, server: u64) -> bool {
    let away = is_away(server);
    let offered = storage::get(&format!("sunbird:hidden-channels:{server}"));
    match hook {
        Hook::HiddenBack => away && offered.as_deref() != Some("false"),
        _ => !away && offered.as_deref() == Some("true"),
    }
}

pub fn turn(server: u64) {
    if is_away(server) {
        PUT_AWAY.with_borrow_mut(|away| away.retain(|(held, _)| *held != server));
    } else {
        let Some(held) = put_away(server) else {
            toast("Couldn't hide the hidden channels");
            return;
        };
        PUT_AWAY.with_borrow_mut(|away| away.push(held));
        if OPEN.with_borrow(|open| open.as_ref().is_some_and(|open| open.guild == server)) {
            close();
        }
    }
    save();
}

pub fn turn_open() {
    if let Some(server) = OPEN.with_borrow(|open| open.as_ref().map(|open| open.guild)) {
        turn(server);
    }
}

const fn number(field: &Field) -> Option<i64> {
    match field {
        Field::Integer(number) => Some(*number),
        _ => None,
    }
}

fn text(field: &Field) -> Option<String> {
    match field {
        Field::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn channel_of(row: &[Field]) -> Option<Channel> {
    let [
        guild,
        kind,
        flags,
        name,
        created,
        parent,
        parent_flags,
        last,
        paid,
    ] = row
    else {
        return None;
    };
    let open = |flags: &Field| number(flags).is_some_and(|flags| flags & OBFUSCATED == 0);
    Some(Channel {
        guild: u64::try_from(number(guild)?).ok()?,
        kind: number(kind)?,
        name: text(name).filter(|_| open(flags)),
        created: number(created),
        last: number(last),
        category: text(parent).filter(|_| open(parent_flags)),
        paid: number(paid) == Some(1),
    })
}

const fn kind_name(kind: i64) -> &'static str {
    match kind {
        2 => "Voice",
        5 => "Announcement",
        13 => "Stage",
        15 => "Forum",
        16 => "Media",
        _ => "Text",
    }
}

fn room(channel: u64) -> Vec<u64> {
    storage::get(&format!("sunbird:voice-room:{channel}"))
        .and_then(|people| Json::parse(&people))
        .map_or_default(|people| people.items().iter().filter_map(Json::unsigned).collect())
}

fn create(component: &Component) -> Option<Node> {
    Node::create(Hook::HiddenPart.into(), component).ok()
}

fn put(parent: &Node, child: Option<Node>) {
    if let Some(child) = child {
        parent.insert(&child, None);
    }
}

fn line(value: &str, style: TextStyle) -> Option<Node> {
    create(&parts::text(value, style, None))
}

async fn people(channel: u64, guild: u64) -> (Vec<u64>, Option<Node>) {
    let there = room(channel);
    let found = if there.is_empty() {
        Vec::new()
    } else {
        sql(
            PEOPLE.to_owned(),
            vec![format!("{there:?}"), format!("{guild:020}")],
        )
        .await
        .inspect_err(|err| write(Level::Warn, &format!("hidden channels: {err}")))
        .map_or_default(|found| found.rows)
    };
    let section = drawn_people(&there, &found);
    (there, section)
}

fn drawn_people(there: &[u64], found: &[Vec<Field>]) -> Option<Node> {
    if there.is_empty() {
        return None;
    }
    let section = create(&parts::row(Space::Md, true))?;
    mark(&section, "center");
    for &user in there.iter().take(MOST_FACES) {
        let known = found.iter().find_map(|row| match row.as_slice() {
            [Field::Integer(id), name, face] if u64::try_from(*id) == Ok(user) => {
                Some((text(name), text(face)))
            }
            _ => None,
        });
        let (name, face) = known.unwrap_or_default();
        let row = create(&parts::row(Space::Sm, false))?;
        let picture = create(&Component::Image(Image {
            url: avatar(user, face.as_deref(), 64),
            width: FACE,
            height: FACE,
        }));
        if let Some(picture) = picture {
            mark(&picture, "round");
            row.insert(&picture, None);
        }
        let name = name.unwrap_or_else(|| "Someone".to_owned());
        put(&row, line(&name, TextStyle::Body));
        section.insert(&row, None);
    }
    if there.len() > MOST_FACES {
        let more = format!("{} more", there.len() - MOST_FACES);
        put(&section, line(&more, TextStyle::Muted));
    }
    Some(section)
}

fn facts(channel: &Channel) -> Option<Node> {
    let facts = create(&parts::row(Space::Md, true))?;
    let day = |at: i64| times::shown(at, times::TimeStyle::Date);
    for (label, value) in [
        ("Category", channel.category.clone()),
        ("Created", channel.created.map(day)),
        ("Last message", channel.last.map(day)),
    ] {
        if let Some(value) = value {
            let pair = create(&parts::column(Space::None, Align::Center))?;
            put(&pair, line(label, TextStyle::Label));
            put(&pair, line(&value, TextStyle::Body));
            facts.insert(&pair, None);
        }
    }
    Some(facts)
}

pub async fn show(channel: u64) {
    let asked = ask();
    let found = sql(CHANNEL.to_owned(), vec![format!("{channel:020}")])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("hidden channels: {err}")));
    let known = found.ok().and_then(|found| channel_of(found.rows.first()?));
    let Some(about) = known else {
        toast("Discord has nothing about this channel on this PC yet");
        return;
    };
    let people = if VOICE.contains(&about.kind) {
        Some(people(channel, about.guild).await)
    } else {
        None
    };
    if ASKED.get() == asked && draw(channel, &about, people).is_none() {
        toast("Couldn't show this channel");
    }
}

fn draw(channel: u64, about: &Channel, people: Option<(Vec<u64>, Option<Node>)>) -> Option<()> {
    let root = Node::create(
        Hook::HiddenPage.into(),
        &parts::column(Space::Md, Align::Center),
    )
    .ok()?;
    let card = create(&parts::column(Space::Md, Align::Center))?;
    card.insert(&facts(about)?, None);
    if let Some((_, Some(section))) = &people {
        card.insert(section, None);
    }
    root.insert(&card, None);
    let away = Node::create(
        Hook::HiddenAway.into(),
        &parts::glyph(
            "Hide Hidden Channels",
            Icon::Mana("EyeSlash".to_owned()),
            ButtonStyle::Ghost,
        ),
    )
    .ok()?;
    root.insert(&away, None);

    let kind = kind_name(about.kind).to_lowercase();
    let title = about
        .name
        .clone()
        .unwrap_or_else(|| format!("Hidden {kind} channel"));
    let name = about.name.as_deref().unwrap_or(NO_ACCESS);
    let access = if about.name.is_some() {
        "You don't have access to this channel."
    } else {
        "You don't have access, so Discord hides its name and contents."
    };
    let paid = if about.paid {
        "\nPart of a paid role in this server."
    } else {
        ""
    };
    let slot = format!("channel-page-{channel}:{title}\n{name}\n{access}{paid}");
    let Ok(page) = mount(&slot, &root) else {
        write(
            Level::Info,
            "hidden channels: another place was opened first",
        );
        return Some(());
    };
    OPEN.set(Some(Open {
        _page: page,
        card,
        channel,
        guild: about.guild,
        people,
    }));
    Some(())
}

pub async fn voice_changed() {
    let shown = OPEN.with_borrow(|open| {
        let open = open.as_ref()?;
        let (there, _) = open.people.as_ref()?;
        (room(open.channel) != *there).then_some((open.channel, open.guild))
    });
    let Some((channel, guild)) = shown else {
        return;
    };
    let asked = ASKED.get();
    let (there, section) = people(channel, guild).await;
    if ASKED.get() != asked {
        return;
    }
    OPEN.with_borrow_mut(|open| {
        let Some(open) = open else {
            return;
        };
        if let Some((_, Some(old))) = open.people.take() {
            open.card.remove(&old);
        }
        if let Some(section) = &section {
            open.card.insert(section, None);
        }
        open.people = Some((there, section));
    });
}
