use std::cell::{Cell, RefCell};

use crate::Hook;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{
    Action, Align, Choice, Component, Dialog, DialogSize, Image, MenuTarget, MessageAction,
    Mounted, Node, Scroll, Select, SelectEntry, Space, Stack, Text, TextStyle, add_menu_action,
    mount, open_dialog, toast,
};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const LEVELS: [&str; 5] = ["None", "Low", "Medium", "High", "Highest"];
const LIST_HEIGHT: u32 = 480;
const ICON: u32 = 48;
const AVATAR: u32 = 32;
const OWNER: u32 = 20;
const BANNER: (u32, u32) = (594, 334);
const DEFAULT_AVATARS: u64 = 6;
const FRIEND: i64 = 1;
const BLOCKED: i64 = 2;
const IGNORED: i64 = 0;
const NO_SERVER: &str = "Discord has nothing about this server on this PC yet";
const LOADED_ONLY: &str = "Only people Discord has loaded on this PC";
const NO_MENU: &str = "the menu on a server was not found in this Discord build";

const SERVER: &str = "SELECT \
    json_extract(g, '$.properties.name'), \
    json_extract(g, '$.properties.description'), \
    json_extract(g, '$.properties.icon'), \
    json_extract(g, '$.properties.owner_id'), \
    (SELECT coalesce(json_extract(CAST(v AS TEXT), '$.global_name') || ' (' || \
        json_extract(CAST(v AS TEXT), '$.username') || ')', \
        json_extract(CAST(v AS TEXT), '$.username')) FROM users \
        WHERE k = substr('00000000000000000000' || json_extract(g, '$.properties.owner_id'), -20)), \
    strftime('%d %m %Y', ((CAST(k AS INTEGER) >> 22) + 1420070400000) / 1000, 'unixepoch', 'localtime'), \
    strftime('%d %m %Y', json_extract(g, '$.joined_at_ms') / 1000, 'unixepoch', 'localtime'), \
    json_extract(g, '$.properties.vanity_url_code'), \
    json_extract(g, '$.properties.preferred_locale'), \
    json_extract(g, '$.properties.verification_level'), \
    json_extract(g, '$.properties.premium_subscription_count'), \
    json_extract(g, '$.properties.premium_tier'), \
    json_extract(g, '$.properties.banner'), \
    (SELECT json_extract(CAST(v AS TEXT), '$.avatar') FROM users \
        WHERE k = substr('00000000000000000000' || json_extract(g, '$.properties.owner_id'), -20)), \
    (SELECT count(*) FROM channels c WHERE c.k GLOB server.k || ':*' \
        AND json_extract(CAST(c.v AS TEXT), '$.type') NOT IN (4, 10, 11, 12)), \
    json_array_length(g, '$.roles') - 1 \
    FROM (SELECT k, CAST(v AS TEXT) AS g FROM guilds WHERE k = ?) server";

const PEOPLE: &str = "SELECT \
    CASE json_extract(CAST(r.v AS TEXT), '$.type') WHEN 1 THEN 1 WHEN 2 THEN 2 ELSE 0 END, \
    CAST(r.k AS INTEGER), \
    coalesce(json_extract(CAST(m.v AS TEXT), '$.nick'), \
        json_extract(CAST(u.v AS TEXT), '$.global_name'), \
        json_extract(CAST(u.v AS TEXT), '$.username')), \
    json_extract(CAST(u.v AS TEXT), '$.username'), \
    json_extract(CAST(u.v AS TEXT), '$.avatar') \
    FROM relationships r JOIN members m ON m.k = ? || ':' || r.k \
    LEFT JOIN users u ON u.k = r.k \
    WHERE json_extract(CAST(r.v AS TEXT), '$.type') IN (1, 2) \
    OR json_extract(CAST(r.v AS TEXT), '$.user_ignored') = 1 \
    ORDER BY 3 COLLATE NOCASE";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Server,
    Friends,
    Blocked,
    Ignored,
}

const TABS: [(Tab, &str, &str); 4] = [
    (Tab::Server, "server", "Server Info"),
    (Tab::Friends, "friends", "Friends"),
    (Tab::Blocked, "blocked", "Blocked Users"),
    (Tab::Ignored, "ignored", "Ignored Users"),
];

struct Person {
    kind: i64,
    id: u64,
    name: String,
    username: Option<String>,
    avatar: Option<String>,
}

#[derive(Default)]
struct Server {
    icon: Option<String>,
    banner: Option<String>,
    owner: Option<String>,
    facts: Vec<(&'static str, String)>,
    people: Vec<Person>,
}

struct Open {
    _dialog: Mounted,
    root: Node,
    body: Option<Node>,
    server: Server,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

pub fn row() -> Result<Action, String> {
    let action = MessageAction {
        row: Choice {
            label: "Server Info".to_owned(),
            icon: None,
            danger: false,
        },
        priority: 0,
        conditional: false,
        children: Vec::new(),
    };
    add_menu_action(Hook::ServerInfo.into(), MenuTarget::Guild, &action)
        .map_err(|_| NO_MENU.to_owned())
}

pub fn close() {
    ASKED.set(ASKED.get().wrapping_add(1));
    OPEN.take();
}

fn text_of(field: &Field) -> Option<String> {
    match field {
        Field::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

const fn number_of(field: &Field) -> Option<i64> {
    match field {
        Field::Integer(number) => Some(*number),
        _ => None,
    }
}

fn date(field: &Field) -> Option<String> {
    let text = text_of(field)?;
    let mut parts = text.split(' ');
    let day = parts.next()?.trim_start_matches('0');
    let month = parts.next()?.parse::<usize>().ok()?.checked_sub(1)?;
    let year = parts.next()?;
    Some(format!("{day} {} {year}", MONTHS.get(month)?))
}

fn facts(row: &[Field]) -> Option<Vec<(&'static str, String)>> {
    let [
        _,
        _,
        _,
        owner_id,
        owner,
        created,
        joined,
        vanity,
        locale,
        level,
        boosts,
        tier,
        _,
        _,
        channels,
        roles,
    ] = row
    else {
        return None;
    };
    let count = |field: &Field| number_of(field).map(|number| number.max(0).to_string());
    let level = number_of(level)
        .and_then(|level| usize::try_from(level).ok())
        .and_then(|level| LEVELS.get(level))
        .map(|level| (*level).to_owned());
    let boosts = format!(
        "{} (Level {})",
        number_of(boosts).unwrap_or_default(),
        number_of(tier).unwrap_or_default()
    );
    let shown = [
        (
            "Server Owner",
            text_of(owner).or_else(|| text_of(owner_id).map(|id| format!("ID {id}"))),
        ),
        ("Created At", date(created)),
        ("Joined At", date(joined)),
        (
            "Vanity Link",
            text_of(vanity).map(|code| format!("discord.gg/{code}")),
        ),
        ("Preferred Locale", text_of(locale)),
        ("Verification Level", level),
        ("Server Boosts", Some(boosts)),
        ("Channels", count(channels)),
        ("Roles", count(roles)),
    ];
    Some(
        shown
            .into_iter()
            .map(|(title, value)| (title, value.unwrap_or_else(|| "-".to_owned())))
            .collect(),
    )
}

fn person(row: &[Field]) -> Option<Person> {
    let [kind, id, name, username, avatar] = row else {
        return None;
    };
    let id = u64::try_from(number_of(id)?).ok()?;
    Some(Person {
        kind: number_of(kind)?,
        id,
        name: text_of(name).unwrap_or_else(|| format!("ID {id}")),
        username: text_of(username),
        avatar: text_of(avatar),
    })
}

fn create(component: &Component) -> Option<Node> {
    Node::create(Hook::InfoPart.into(), component).ok()
}

const fn stack(gap: Space, align: Align) -> Stack {
    Stack {
        gap,
        align,
        wrap: false,
    }
}

fn text(value: &str, style: TextStyle) -> Option<Node> {
    create(&Component::Text(Text {
        value: value.to_owned(),
        style,
        color: None,
    }))
}

fn picture(url: String, (width, height): (u32, u32)) -> Option<Node> {
    create(&Component::Image(Image { url, width, height }))
}

fn round(url: String, size: u32) -> Option<Node> {
    let picture = picture(url, (size, size))?;
    let _ = mount("hint:round", &picture);
    Some(picture)
}

fn put(parent: &Node, child: Option<Node>) {
    if let Some(child) = child {
        parent.insert(&child, None);
    }
}

fn scroll(max_height: Option<u32>, columns: u8) -> Option<Node> {
    create(&Component::Scroll(Scroll {
        max_height,
        columns,
    }))
}

fn fact(title: &str, value: &str, face: Option<&String>) -> Option<Node> {
    let pair = create(&Component::Column(stack(Space::Xs, Align::Start)))?;
    put(&pair, text(title, TextStyle::Label));
    let value = text(value, TextStyle::Body);
    if let Some(face) = face {
        let line = create(&Component::Row(stack(Space::Xs, Align::Center)))?;
        put(&line, round(face.clone(), OWNER));
        put(&line, value);
        pair.insert(&line, None);
    } else {
        put(&pair, value);
    }
    Some(pair)
}

fn avatar(id: u64, hash: Option<&String>) -> String {
    hash.map_or_else(
        || {
            format!(
                "https://cdn.discordapp.com/embed/avatars/{}.png",
                (id >> 22) % DEFAULT_AVATARS
            )
        },
        |hash| format!("https://cdn.discordapp.com/avatars/{id}/{hash}.webp?size=64"),
    )
}

fn person_row(person: &Person) -> Option<Node> {
    let row = create(&Component::Row(stack(Space::Sm, Align::Center)))?;
    put(
        &row,
        round(avatar(person.id, person.avatar.as_ref()), AVATAR),
    );
    put(&row, text(&person.name, TextStyle::Body));
    if let Some(username) = person
        .username
        .as_ref()
        .filter(|name| **name != person.name)
    {
        put(&row, text(username, TextStyle::Muted));
    }
    Some(row)
}

impl Server {
    fn those(&self, tab: Tab) -> impl Iterator<Item = &Person> {
        let kind = match tab {
            Tab::Server => None,
            Tab::Friends => Some(FRIEND),
            Tab::Blocked => Some(BLOCKED),
            Tab::Ignored => Some(IGNORED),
        };
        self.people
            .iter()
            .filter(move |person| Some(person.kind) == kind)
    }

    fn tabs(&self) -> Option<Node> {
        let entries = TABS
            .into_iter()
            .map(|(tab, value, label)| SelectEntry {
                value: value.to_owned(),
                label: if tab == Tab::Server {
                    label.to_owned()
                } else {
                    format!("{label} ({})", self.those(tab).count())
                },
            })
            .collect();
        let select = Select {
            entries,
            selected: Some(TABS[0].1.to_owned()),
        };
        let tag = Hook::InfoTabs.into();
        Node::create_segmented(tag, &select)
            .or_else(|_| Node::create_select(tag, &select))
            .ok()
    }

    fn body(&self, tab: Tab) -> Option<Node> {
        let body = create(&Component::Column(stack(Space::Md, Align::Stretch)))?;
        if tab == Tab::Server {
            if let Some(icon) = &self.icon {
                put(&body, picture(icon.clone(), (ICON, ICON)));
            }
            let page = scroll(Some(LIST_HEIGHT), 1)?;
            let parts = create(&Component::Column(stack(Space::Md, Align::Stretch)))?;
            if let Some(banner) = &self.banner {
                let middle = create(&Component::Column(stack(Space::None, Align::Center)))?;
                put(&middle, picture(banner.clone(), BANNER));
                parts.insert(&middle, None);
            }
            let grid = scroll(None, 3)?;
            for (index, (title, value)) in self.facts.iter().enumerate() {
                let face = self.owner.as_ref().filter(|_| index == 0);
                put(&grid, fact(title, value, face));
            }
            parts.insert(&grid, None);
            page.insert(&parts, None);
            body.insert(&page, None);
            return Some(body);
        }
        put(&body, text(LOADED_ONLY, TextStyle::Muted));
        if self.those(tab).next().is_none() {
            put(&body, text("Nobody", TextStyle::Body));
            return Some(body);
        }
        let list = scroll(Some(LIST_HEIGHT), 1)?;
        for person in self.those(tab) {
            put(&list, person_row(person));
        }
        body.insert(&list, None);
        Some(body)
    }
}

impl Open {
    fn draw(&mut self, tab: Tab) {
        if let Some(old) = self.body.take() {
            self.root.remove(&old);
        }
        self.body = self.server.body(tab);
        if let Some(body) = &self.body {
            self.root.insert(body, None);
        }
    }
}

pub fn picked(value: &str) {
    let Some((tab, ..)) = TABS.into_iter().find(|(_, name, _)| *name == value) else {
        return;
    };
    OPEN.with_borrow_mut(|open| {
        if let Some(open) = open {
            open.draw(tab);
        }
    });
}

pub async fn show(guild: u64) {
    close();
    let asked = ASKED.get();
    let key = format!("{guild:020}");
    let found = sql(SERVER.to_owned(), vec![key.clone()]).await;
    let people = sql(PEOPLE.to_owned(), vec![key]).await;
    if ASKED.get() != asked {
        return;
    }
    for reason in [found.as_ref().err(), people.as_ref().err()]
        .into_iter()
        .flatten()
    {
        write(Level::Warn, &format!("server info: {reason}"));
    }
    let row = found.ok().and_then(|found| found.rows.into_iter().next());
    let Some((row, facts)) = row.and_then(|row| facts(&row).map(|facts| (row, facts))) else {
        toast(NO_SERVER);
        return;
    };
    let server = Server {
        icon: text_of(&row[2])
            .map(|hash| format!("https://cdn.discordapp.com/icons/{guild}/{hash}.webp?size=160")),
        banner: text_of(&row[12]).map(|hash| {
            format!("https://cdn.discordapp.com/banners/{guild}/{hash}.webp?size=1024")
        }),
        owner: text_of(&row[4])
            .and_then(|_| text_of(&row[3])?.parse().ok())
            .map(|owner| avatar(owner, text_of(&row[13]).as_ref())),
        facts,
        people: people
            .map_or_default(|found| found.rows.iter().filter_map(|row| person(row)).collect()),
    };
    let title = text_of(&row[0]).unwrap_or_else(|| "Server Info".to_owned());
    if draw(title, text_of(&row[1]), server).is_none() {
        toast("Couldn't open Server Info");
    }
}

fn draw(title: String, subtitle: Option<String>, server: Server) -> Option<()> {
    let root = Node::create(
        Hook::InfoDialog.into(),
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )
    .ok()?;
    put(&root, server.tabs());
    let dialog = open_dialog(
        &Dialog {
            title,
            subtitle,
            size: DialogSize::Large,
        },
        &root,
        None,
    )
    .ok()?;
    let mut open = Open {
        _dialog: dialog,
        root,
        body: None,
        server,
    };
    open.draw(Tab::Server);
    OPEN.set(Some(open));
    Some(())
}
