use std::cell::{Cell, RefCell};

use plumecord_sdk::avatar;

use crate::parts::{self, mark};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{
    Action, Align, Component, Dialog, DialogSize, Image, MenuTarget, MessageAction, Mounted, Node,
    Scroll, Select, SelectEntry, Space, TextStyle, add_menu_action, open_dialog, open_url, toast,
};
use crate::{Hook, fields, rows, times};

const LEVELS: [&str; 5] = ["None", "Low", "Medium", "High", "Highest"];
const LIST_HEIGHT: u32 = 480;
const ICON: u32 = 48;
const AVATAR: u32 = 32;
const OWNER: u32 = 20;
const BANNER: (u32, u32) = (594, 334);
const LARGE_ICON: u32 = 480;
const LETTERS: usize = 5;
const FRIEND: i64 = 1;
const BLOCKED: i64 = 2;
const SORTING: &str = "sorting";
const NO_SERVER: &str = "Discord has nothing about this server on this PC yet";
const LOADED_ONLY: &str = "Only people Discord has loaded on this PC";
const NO_MENU: &str = "the menu on a server was not found in this Discord version";

const SERVER: &str = "SELECT \
    json_extract(g, '$.properties.name'), \
    json_extract(g, '$.properties.description'), \
    json_extract(g, '$.properties.icon'), \
    json_extract(g, '$.properties.owner_id'), \
    (SELECT coalesce(json_extract(CAST(v AS TEXT), '$.global_name') || ' (' || \
        json_extract(CAST(v AS TEXT), '$.username') || ')', \
        json_extract(CAST(v AS TEXT), '$.username')) FROM users \
        WHERE k = substr('00000000000000000000' || json_extract(g, '$.properties.owner_id'), -20)), \
    ((CAST(k AS INTEGER) >> 22) + 1420070400000) / 1000, \
    json_extract(g, '$.joined_at_ms') / 1000, \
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
    json_extract(CAST(r.v AS TEXT), '$.type'), \
    coalesce(json_extract(CAST(r.v AS TEXT), '$.user_ignored'), 0), \
    CAST(r.k AS INTEGER), \
    coalesce(json_extract(CAST(m.v AS TEXT), '$.nick'), \
        json_extract(CAST(u.v AS TEXT), '$.global_name'), \
        json_extract(CAST(u.v AS TEXT), '$.username')), \
    json_extract(CAST(u.v AS TEXT), '$.username'), \
    json_extract(CAST(u.v AS TEXT), '$.avatar') \
    FROM relationships r JOIN members m ON m.k = ? || ':' || r.k \
    LEFT JOIN users u ON u.k = r.k \
    WHERE json_extract(CAST(r.v AS TEXT), '$.type') IN (1, 2) \
    OR json_extract(CAST(r.v AS TEXT), '$.user_ignored') = 1";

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
    kind: Option<i64>,
    ignored: bool,
    id: u64,
    name: String,
    username: Option<String>,
    avatar: Option<String>,
}

struct Server {
    name: String,
    description: Option<String>,
    icon: Option<String>,
    banner: Option<String>,
    owner: Option<(u64, String)>,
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

pub fn sorting() -> Spec {
    fields::select_from(
        SORTING,
        "Sorting",
        "The order of friends, blocked and ignored people",
        &[
            ("username", "Username"),
            ("displayname", "Display name"),
            ("none", "Don't sort"),
        ],
        "displayname",
    )
}

fn sort(people: &mut [Person]) {
    match fields::text_of(SORTING).as_str() {
        "none" => {}
        "username" => people.sort_by_cached_key(|person| {
            person
                .username
                .as_ref()
                .unwrap_or(&person.name)
                .to_lowercase()
        }),
        _ => people.sort_by_cached_key(|person| person.name.to_lowercase()),
    }
}

pub fn row() -> Result<Action, String> {
    let action = MessageAction {
        conditional: false,
        ..rows::row("Server Info", Some("Server"))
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
    Some(times::shown(number_of(field)?, times::TimeStyle::Date))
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
    let [kind, ignored, id, name, username, avatar] = row else {
        return None;
    };
    let id = u64::try_from(number_of(id)?).ok()?;
    Some(Person {
        kind: number_of(kind),
        ignored: number_of(ignored) == Some(1),
        id,
        name: text_of(name).unwrap_or_else(|| format!("ID {id}")),
        username: text_of(username),
        avatar: text_of(avatar),
    })
}

fn create(component: &Component) -> Option<Node> {
    Node::create(Hook::InfoPart.into(), component).ok()
}

fn text(value: &str, style: TextStyle) -> Option<Node> {
    create(&parts::text(value, style, None))
}

fn pressed(hook: Hook, component: &Component) -> Option<Node> {
    let node = Node::create(hook.into(), component).ok()?;
    mark(&node, "press");
    Some(node)
}

const fn picture(url: String, (width, height): (u32, u32)) -> Component {
    Component::Image(Image { url, width, height })
}

fn round(url: String, size: u32) -> Option<Node> {
    let picture = create(&picture(url, (size, size)))?;
    mark(&picture, "round");
    Some(picture)
}

fn letters(name: &str) -> String {
    name.replace("'s ", " ")
        .split_whitespace()
        .flat_map(|word| {
            let mut inside = false;
            word.chars().filter(move |&letter| {
                let part = letter.is_alphanumeric() || letter == '_';
                let shown = !(part && inside);
                inside = part;
                shown
            })
        })
        .take(LETTERS)
        .collect()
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

fn fact(title: &str, value: &str, owner: Option<&String>) -> Option<Node> {
    let pair = create(&parts::column(Space::Xs, Align::Start))?;
    put(&pair, text(title, TextStyle::Label));
    let value = text(value, TextStyle::Body);
    if let Some(face) = owner {
        let line = pressed(Hook::InfoOwner, &parts::row(Space::Xs, false))?;
        mark(&line, "small");
        put(&line, round(face.clone(), OWNER));
        put(&line, value);
        pair.insert(&line, None);
    } else {
        put(&pair, value);
    }
    Some(pair)
}

fn person_row(index: usize, person: &Person) -> Option<Node> {
    let row = pressed(
        Hook::InfoPerson(u32::try_from(index).ok()?),
        &parts::row(Space::Sm, false),
    )?;
    put(
        &row,
        round(avatar(person.id, person.avatar.as_deref(), 64), AVATAR),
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
    fn those(&self, tab: Tab) -> impl Iterator<Item = (usize, &Person)> {
        self.people
            .iter()
            .enumerate()
            .filter(move |(_, person)| match tab {
                Tab::Server => false,
                Tab::Friends => person.kind == Some(FRIEND),
                Tab::Blocked => person.kind == Some(BLOCKED),
                Tab::Ignored => person.ignored,
            })
    }

    fn header(&self) -> Option<Node> {
        let row = create(&parts::row(Space::Sm, false))?;
        let icon = if let Some(icon) = &self.icon {
            pressed(Hook::InfoIcon, &picture(icon.clone(), (ICON, ICON)))
        } else {
            let tile = text(&letters(&self.name), TextStyle::Body)?;
            mark(&tile, "letters");
            Some(tile)
        };
        put(&row, icon);
        let names = create(&parts::column(Space::Xs, Align::Start))?;
        put(&names, text(&self.name, TextStyle::Heading));
        if let Some(description) = &self.description {
            put(&names, text(description, TextStyle::Muted));
        }
        row.insert(&names, None);
        Some(row)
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
        let body = create(&parts::column(Space::Md, Align::Stretch))?;
        if tab == Tab::Server {
            let page = scroll(Some(LIST_HEIGHT), 1)?;
            let parts = create(&parts::column(Space::Md, Align::Stretch))?;
            if let Some(banner) = &self.banner {
                let middle = create(&parts::column(Space::None, Align::Center))?;
                put(
                    &middle,
                    pressed(Hook::InfoBanner, &picture(banner.clone(), BANNER)),
                );
                parts.insert(&middle, None);
            }
            let grid = scroll(None, 3)?;
            mark(&grid, "even");
            for (index, (title, value)) in self.facts.iter().enumerate() {
                let face = self.owner.as_ref().filter(|_| index == 0);
                let face = face.map(|(_, face)| face);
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
        for (index, person) in self.those(tab) {
            put(&list, person_row(index, person));
        }
        body.insert(&list, None);
        Some(body)
    }

    fn large(&self, icon: bool) -> Option<Node> {
        let (url, size) = if icon {
            (self.icon.as_ref()?, (LARGE_ICON, LARGE_ICON))
        } else {
            (self.banner.as_ref()?, (0, 0))
        };
        let url = url.replace("size=160", "size=1024");
        let body = create(&parts::column(Space::Sm, Align::Center))?;
        put(&body, pressed(Hook::InfoLarge, &picture(url, size)));
        put(
            &body,
            text("Click the picture to go back", TextStyle::Muted),
        );
        Some(body)
    }
}

impl Open {
    fn draw(&mut self, body: Option<Node>) {
        if let Some(old) = self.body.take() {
            self.root.remove(&old);
        }
        self.body = body;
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
            open.draw(open.server.body(tab));
        }
    });
}

pub fn enlarge(icon: bool) {
    OPEN.with_borrow_mut(|open| {
        if let Some(open) = open
            && let Some(large) = open.server.large(icon)
        {
            open.draw(Some(large));
        }
    });
}

fn open_profile(user: Option<u64>) {
    let Some(user) = user else {
        return;
    };
    close();
    if open_url(&format!("https://discord.com/users/{user}")).is_err() {
        toast("Couldn't open the profile");
    }
}

fn of_server<T>(read: impl FnOnce(&Server) -> Option<T>) -> Option<T> {
    OPEN.with_borrow(|open| read(&open.as_ref()?.server))
}

pub fn open_owner() {
    open_profile(of_server(|server| server.owner.as_ref().map(|(id, _)| *id)));
}

pub fn open_person(index: u32) {
    open_profile(of_server(|server| {
        let index = usize::try_from(index).ok()?;
        server.people.get(index).map(|person| person.id)
    }));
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
    let mut people = people.map_or_default(|found| {
        found
            .rows
            .iter()
            .filter_map(|row| person(row))
            .collect::<Vec<_>>()
    });
    sort(&mut people);
    let server = Server {
        name: text_of(&row[0]).unwrap_or_else(|| "Server".to_owned()),
        description: text_of(&row[1]),
        icon: text_of(&row[2])
            .map(|hash| format!("https://cdn.discordapp.com/icons/{guild}/{hash}.webp?size=160")),
        banner: text_of(&row[12]).map(|hash| {
            format!("https://cdn.discordapp.com/banners/{guild}/{hash}.webp?size=1024")
        }),
        owner: text_of(&row[3])
            .and_then(|owner| owner.parse().ok())
            .map(|owner| (owner, avatar(owner, text_of(&row[13]).as_deref(), 64))),
        facts,
        people,
    };
    if draw(server).is_none() {
        toast("Couldn't open Server Info");
    }
}

fn draw(server: Server) -> Option<()> {
    let root = Node::create(
        Hook::InfoDialog.into(),
        &parts::column(Space::Md, Align::Stretch),
    )
    .ok()?;
    put(&root, server.header());
    put(&root, server.tabs());
    let dialog = open_dialog(
        &Dialog {
            title: "Server Info".to_owned(),
            subtitle: None,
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
    open.draw(open.server.body(Tab::Server));
    OPEN.set(Some(open));
    Some(())
}
