use std::cell::{Cell as Flag, RefCell};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::sunbird::plugin::host::{current_user, now};
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Value, get as setting};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, Button, ButtonStyle, Choice, Component, Image, Input, InputStyle, Mounted, Node,
    Scroll, Select, SelectEntry, Space, Stack, Text, TextStyle, choose, copy, mount, notify,
    open_page, open_url, toast,
};
use sunbird_sdk::Slot;

use crate::clearing::forget_all;
use crate::markup::Piece;
use crate::rules::{CAPS, Key, PAGE, Query, Subject, Tab, in_tab, matches, parse_query, shown};
use crate::times;
use crate::{
    Entry, Hook, InGuild, Kept, NAMES, Names, Options, PER_PAGE, SHOW_BUTTON, SORT_NEWEST, STATE,
    Toggle, cell_text, confirm_clear, excluded_entry, files, has_history, host, kept_rows, last_at,
    learn_names, markup, menus, names_in, remove, rows, switch,
};

const TITLE: &str = "Message log";
const RED: u32 = 0x00F2_3F43;
const PLACES_LIMIT: usize = 1024;
const BANNER_TEXT: usize = 200;
const DISCORD_FILES: [&str; 3] = [
    "https://cdn.discordapp.com/",
    "https://media.discordapp.net/",
    "https://images-ext-1.discordapp.net/",
];
const AVATAR: u32 = 40;
const LARGE_EMOJI: usize = 30;
const PIECES: usize = 600;
const DEFAULT_AVATARS: u64 = 6;
const LIST_HEIGHT: u32 = 420;
const COPY_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 2h12a2 2 0 0 1 2 2v12h-2.5V4.5H8zM4 6h10a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z"/></svg>"#;
const REMOVE_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 2h6l1 2h5v2.5H3V4h5zM5 8.5h14L18 22H6z"/></svg>"#;
const JUMP_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 10.7h12.6l-4.4-4.4L13 4.5l7.5 7.5-7.5 7.5-1.8-1.8 4.4-4.4H3z"/></svg>"#;
const PERSON_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 12a5 5 0 1 0 0-10 5 5 0 0 0 0 10zm0 2c-5 0-9 2.6-9 6v2h18v-2c0-3.4-4-6-9-6z"/></svg>"#;
const MORE_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4zm7 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4zm7 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4z"/></svg>"#;
const TABS: [(Tab, &str, &str); 4] = [
    (Tab::Deleted, "deleted", "Deleted"),
    (Tab::Edited, "edited", "Edited"),
    (Tab::GhostPings, "ghost", "Ghost Pinged"),
    (Tab::All, "all", "All"),
];
const NEWEST: &str = "newestFirst";
const PICTURES: usize = 4;
const PICTURE_WIDTH: u64 = 240;
const PICTURE_HEIGHT: u64 = 180;

pub struct EntryPoints {
    _menus: Vec<Action>,
    _jump: Option<Switch>,
}

enum Tabs {
    Segmented,
    Buttons(Vec<Node>),
}

struct Window {
    _page: Mounted,
    root: Node,
    body: Node,
    tabs: Tabs,
    tab: Tab,
    query: Query,
    pages: usize,
    newest: bool,
    footer: String,
    rows: Vec<u64>,
}

#[derive(Clone, Default)]
struct Spot {
    channel: Option<String>,
    server: Option<String>,
    guild: u64,
}

struct Shown {
    id: u64,
    entry: Entry,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
    static DRAWS: Flag<u64> = const { Flag::new(0) };
    static PLACES: RefCell<HashMap<u64, Spot>> = RefCell::new(HashMap::new());
}

pub fn entry_points() -> Result<EntryPoints, String> {
    show_button();
    let menus = menus::offer();
    if menus.is_empty() && BUTTON.with_borrow(Option::is_none) {
        return Err("This Discord version has no place for the Message log button".to_owned());
    }
    Ok(EntryPoints {
        _menus: menus,
        _jump: take("jump-links")
            .inspect_err(|err| write(Level::Info, &format!("jumping opens links ({err:?})")))
            .ok(),
    })
}

impl Drop for EntryPoints {
    fn drop(&mut self) {
        BUTTON.set(None);
    }
}

pub fn show_button() {
    let button = (switch(SHOW_BUTTON) && host::wanted(Toggle::MessageLoggerEnhanced))
        .then(|| {
            create(
                Hook::OpenLog,
                &Component::Button(Button {
                    label: "Open Logs".to_owned(),
                    icon: Some(Icon::Mana("ClipboardList".to_owned())),
                    style: ButtonStyle::Icon,
                    active: false,
                    disabled: false,
                }),
            )
        })
        .flatten()
        .and_then(|node| {
            mount(Slot::HeaderActions.name(), &node)
                .inspect_err(|err| write(Level::Info, &format!("no header button ({err:?})")))
                .ok()
        });
    BUTTON.set(button);
}

pub fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component)
        .inspect_err(|err| write(Level::Warn, &format!("drawing the message log: {err:?}")))
        .ok()
}

pub const fn stack(gap: Space, align: Align) -> Stack {
    Stack {
        gap,
        align,
        wrap: true,
    }
}

fn text(value: &str, style: TextStyle, color: Option<u32>) -> Option<Node> {
    create(
        Hook::Window,
        &Component::Text(Text {
            value: value.to_owned(),
            style,
            color,
        }),
    )
}

fn button(label: &str, tag: Hook, style: ButtonStyle, active: bool) -> Option<Node> {
    create(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon: None,
            style,
            active,
            disabled: false,
        }),
    )
}

fn hint(node: Node, names: &[&str]) -> Node {
    for name in names {
        let _ = mount(&format!("hint:{name}"), &node);
    }
    node
}

pub fn hinted(value: &str, style: TextStyle, color: Option<u32>, name: &str) -> Option<Node> {
    text(value, style, color).map(|node| hint(node, &[name]))
}

fn line(gap: Space, wrap: bool) -> Option<Node> {
    create(
        Hook::Window,
        &Component::Row(Stack {
            gap,
            align: Align::Center,
            wrap,
        }),
    )
}

fn glyph(label: &str, svg: &str, tag: Hook, style: ButtonStyle) -> Option<Node> {
    let node = create(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon: Some(Icon::Svg(svg.to_owned())),
            style,
            active: false,
            disabled: false,
        }),
    )?;
    let tint: &[&str] = if style == ButtonStyle::Danger {
        &["icon", "danger"]
    } else {
        &["icon"]
    };
    Some(hint(node, tint))
}

fn tab_buttons(current: Tab) -> Vec<Component> {
    TABS.iter()
        .map(|&(tab, _, label)| {
            Component::Button(Button {
                label: label.to_owned(),
                icon: None,
                style: ButtonStyle::Pill,
                active: tab == current,
                disabled: false,
            })
        })
        .collect()
}

fn tabs(root: &Node) -> Option<Tabs> {
    let select = Select {
        entries: TABS
            .iter()
            .map(|&(_, value, label)| SelectEntry {
                value: value.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
        selected: Some(TABS[0].1.to_owned()),
    };
    if let Ok(control) = Node::create_segmented(Hook::Tabs.into(), &select) {
        root.insert(&control, None);
        return Some(Tabs::Segmented);
    }
    let bar = create(
        Hook::Window,
        &Component::Row(stack(Space::Sm, Align::Center)),
    )?;
    let mut nodes = Vec::new();
    for (&(tab, ..), component) in TABS.iter().zip(tab_buttons(TABS[0].0)) {
        let node = create(Hook::Pick(tab), &component)?;
        bar.insert(&node, None);
        nodes.push(node);
    }
    root.insert(&bar, None);
    Some(Tabs::Buttons(nodes))
}

async fn footer(front: u64) -> String {
    let Kept { count, json, bots } = kept_rows(front, &Options::load()).await;
    let ending = if count == 1 { "" } else { "s" };
    let used = if count == 0 { 0 } else { json.len() };
    let bots = if bots == 0 {
        String::new()
    } else {
        format!(", {} from bots", size(bots))
    };
    format!(
        "{count} message{ending}, {} of {}{bots}",
        size(used),
        size(CAPS.bytes)
    )
}

fn size(bytes: usize) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        _ if bytes % 1_000_000 < 100_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{}.{} MB", bytes / 1_000_000, bytes / 100_000 % 10),
    }
}

fn build(footer: String, filter: &str) -> Option<Window> {
    let root = create(
        Hook::Window,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    let tabs = tabs(&root)?;
    let search = create(
        Hook::Search,
        &Component::Input(Input {
            initial: filter.to_owned(),
            placeholder: "Filter messages, like user: channel: server: has: before: after:"
                .to_owned(),
            style: InputStyle::Search,
            multiline: false,
        }),
    )?;
    root.insert(&search, None);
    let body = create(
        Hook::Window,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    root.insert(&body, None);
    let page = open_page(TITLE, &root)
        .inspect_err(|err| write(Level::Warn, &format!("opening the message log: {err:?}")))
        .ok()?;
    Some(Window {
        _page: page,
        root,
        body,
        tabs,
        tab: TABS[0].0,
        query: parse_query(filter),
        pages: 1,
        newest: newest_first(),
        footer,
        rows: Vec::new(),
    })
}

fn page_size() -> usize {
    match setting(PER_PAGE) {
        Value::Number(count) => (1..=500_u16)
            .rev()
            .find(|size| f64::from(*size) <= count)
            .map_or(PAGE, usize::from),
        _ => PAGE,
    }
}

fn newest_first() -> bool {
    storage::get(NEWEST).map_or_else(|| switch(SORT_NEWEST), |kept| kept == "true")
}

pub fn forget_sorting() {
    storage::delete(NEWEST);
}

pub async fn open(filter: &str) {
    close();
    let Some(front) = current_user() else {
        toast("Couldn't tell which account is signed in");
        return;
    };
    let Some(window) = build(footer(front).await, filter) else {
        toast("Couldn't open the message log");
        return;
    };
    WINDOW.set(Some(window));
    if current_user() == Some(front) {
        redraw().await;
    } else {
        refresh().await;
    }
}

pub fn close() {
    WINDOW.set(None);
}

pub async fn refresh() {
    if WINDOW.with_borrow(Option::is_none) {
        return;
    }
    let Some(front) = current_user() else {
        close();
        return;
    };
    let footer = footer(front).await;
    if WINDOW
        .with_borrow_mut(|window| window.as_mut().map(|window| window.footer = footer))
        .is_some()
    {
        redraw().await;
    }
}

fn row_id(row: u32) -> Option<u64> {
    let row = usize::try_from(row).ok()?;
    WINDOW.with_borrow(|window| window.as_ref()?.rows.get(row).copied())
}

fn entry(id: u64) -> Option<Entry> {
    STATE.with_borrow(|state| state.seen.get(&id).cloned())
}

fn link(id: u64, entry: &Entry) -> Option<String> {
    let channel = entry.channel?;
    let guild = entry
        .guild
        .map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
    Some(format!(
        "https://discord.com/channels/{guild}/{channel}/{id}"
    ))
}

fn pick(tab: Tab) {
    WINDOW.with_borrow_mut(|window| {
        let Some(window) = window.as_mut() else {
            return;
        };
        window.tab = tab;
        window.pages = 1;
        if let Tabs::Buttons(nodes) = &window.tabs {
            for (node, component) in nodes.iter().zip(tab_buttons(tab)) {
                let _ = node.update(&component);
            }
        }
    });
}

pub async fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::OpenLog, UiEvent::Press) => open("").await,
        (Hook::Window, UiEvent::Dismissed) => close(),
        (Hook::Tabs, UiEvent::Input(value)) => {
            if let Some(&(tab, ..)) = TABS.iter().find(|(_, known, _)| *known == value) {
                pick(tab);
                redraw().await;
            }
        }
        (Hook::Pick(tab), UiEvent::Press) => {
            pick(tab);
            redraw().await;
        }
        (Hook::Search, UiEvent::Input(typed) | UiEvent::Submit(typed)) => {
            WINDOW.with_borrow_mut(|window| {
                if let Some(window) = window.as_mut() {
                    window.query = parse_query(&typed);
                    window.pages = 1;
                }
            });
            redraw().await;
        }
        (Hook::More, UiEvent::Press) => {
            WINDOW.with_borrow_mut(|window| {
                if let Some(window) = window.as_mut() {
                    window.pages += 1;
                }
            });
            redraw().await;
        }
        (Hook::Sort, UiEvent::Press) => {
            WINDOW.with_borrow_mut(|window| {
                if let Some(window) = window.as_mut() {
                    window.newest = !window.newest;
                    let _ = storage::set(NEWEST, if window.newest { "true" } else { "false" });
                }
            });
            redraw().await;
        }
        (Hook::ClearVisible, UiEvent::Press) => clear_visible().await,
        (Hook::SaveFile, UiEvent::Press) => files::save_log().await,
        (Hook::ReadFile, UiEvent::Press) => files::read_log().await,
        (Hook::ClearLog, UiEvent::Press) => {
            confirm_clear().await;
            refresh().await;
        }
        (Hook::Jump(row), UiEvent::Press) => {
            if let Some(link) = row_id(row).and_then(|id| link(id, &entry(id)?)) {
                go(&link);
            }
        }
        (Hook::Profile(row), UiEvent::Press) => {
            if let Some(author) = row_id(row).and_then(entry).and_then(|entry| entry.author) {
                go(&format!("https://discord.com/users/{author}"));
            }
        }
        (Hook::MoreOf(row), press) => {
            let asked = match press {
                UiEvent::Press => true,
                UiEvent::Submit(click) => click == "right",
                _ => false,
            };
            if let Some(id) = row_id(row).filter(|_| asked) {
                more(id).await;
            }
        }
        (Hook::CopyText(row), UiEvent::Press) => {
            if let Some(entry) = row_id(row).and_then(entry) {
                copy(&entry.content);
                toast("Copied the text");
            }
        }
        (Hook::Forget(row), UiEvent::Press) => {
            if let Some(id) = row_id(row) {
                remove(id);
                refresh().await;
            }
        }
        _ => {}
    }
}

fn go(link: &str) {
    if open_url(link).is_ok() {
        close();
    } else {
        toast("Discord didn't open it");
    }
}

async fn more(id: u64) {
    let Some(entry) = entry(id) else {
        return;
    };
    let ids = [
        ("Copy Message Link", link(id, &entry)),
        ("Copy User ID", entry.author.map(|id| id.to_string())),
        ("Copy Message ID", Some(id.to_string())),
        ("Copy Channel ID", entry.channel.map(|id| id.to_string())),
        ("Copy Server ID", entry.guild.map(|id| id.to_string())),
    ];
    let rows = ids
        .into_iter()
        .filter_map(|(label, value)| Some((label, value?)))
        .collect::<Vec<_>>();
    let options = rows
        .iter()
        .map(|(label, _)| Choice {
            label: (*label).to_owned(),
            icon: None,
            danger: false,
        })
        .collect();
    let picked = choose(Some(author_name(&entry)), None, options).await;
    if let Some((label, value)) = picked
        .and_then(|at| usize::try_from(at).ok())
        .and_then(|at| rows.get(at))
    {
        copy(value);
        toast(&label.replacen("Copy", "Copied", 1));
    }
}

async fn clear_visible() {
    let ids =
        WINDOW.with_borrow(|window| window.as_ref().map_or_default(|window| window.rows.clone()));
    if ids.is_empty() {
        return;
    }
    let ending = if ids.len() == 1 { "" } else { "s" };
    let options = [("Clear", true), ("Cancel", false)]
        .map(|(label, danger)| Choice {
            label: label.to_owned(),
            icon: None,
            danger,
        })
        .to_vec();
    let picked = choose(
        Some("Clear Logs".to_owned()),
        Some(format!(
            "Are you sure you want to clear {} log{ending}?",
            ids.len()
        )),
        options,
    )
    .await;
    if picked == Some(0) {
        forget_all(&ids);
        refresh().await;
    }
}

fn holds(entry: &Entry) -> Vec<&'static str> {
    let mut found = Vec::new();
    let snapshot = entry.message.as_deref().and_then(Json::parse);
    let list = |key: &str| {
        snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.get(key))
            .map_or_default(|list| list.items())
    };
    let (files, embeds) = (list("attachments"), list("embeds"));
    let file = |kind: &str| {
        files.iter().any(|file| {
            file.get("content_type")
                .and_then(|value| value.text())
                .is_some_and(|value| value.starts_with(kind))
        })
    };
    let embed = |keys: &[&str]| {
        embeds.iter().any(|embed| {
            keys.iter().any(|key| {
                embed
                    .get(key)
                    .is_some_and(|value| value.kind() != JsonKind::Null)
            })
        })
    };
    for (name, holds) in [
        ("attachment", !entry.attachments.is_empty()),
        ("image", file("image") || embed(&["image", "thumbnail"])),
        ("video", file("video") || embed(&["video"])),
        ("embed", !embeds.is_empty()),
        (
            "link",
            entry.content.contains("http://") || entry.content.contains("https://"),
        ),
    ] {
        if holds {
            found.push(name);
        }
    }
    found
}

fn names_of(entry: &Entry) -> Vec<String> {
    let author = author_json(entry);
    let mut names = ["global_name", "username"]
        .into_iter()
        .filter_map(|key| author.as_ref()?.get(key)?.text())
        .collect::<Vec<_>>();
    if names.is_empty() {
        names.push(named(author.as_ref(), entry));
    }
    names
}

fn subject(id: u64, entry: &Entry, query: &Query) -> Subject {
    let spot = entry
        .channel
        .and_then(|channel| PLACES.with_borrow(|places| places.get(&channel).cloned()))
        .unwrap_or_default();
    Subject {
        id,
        text: searchable(entry),
        author: entry.author,
        author_names: if query.asks(Key::User) {
            names_of(entry)
        } else {
            Vec::new()
        },
        channel: entry.channel,
        channel_name: spot.channel,
        server: entry.guild,
        server_name: spot.server,
        has: if query.asks(Key::Has) {
            holds(entry)
        } else {
            Vec::new()
        },
    }
}

fn logged_channels(front: u64) -> Vec<u64> {
    STATE.with_borrow(|state| {
        state
            .seen
            .values()
            .filter(|entry| entry.owner == Some(front) && has_history(entry))
            .filter_map(|entry| entry.channel)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    })
}

fn searchable(entry: &Entry) -> String {
    let mut text = entry.content.clone();
    for change in &entry.changes {
        text.push('\n');
        text.push_str(&change.text);
    }
    text
}

fn listed(front: u64, tab: Tab, query: &Query, pages: usize, newest: bool) -> (Vec<Shown>, usize) {
    let options = Options::load();
    let mut ids = STATE.with_borrow(|state| {
        state
            .seen
            .iter()
            .filter(|(id, entry)| {
                entry.owner == Some(front)
                    && has_history(entry)
                    && !excluded_entry(&options, entry, Some(front))
                    && in_tab(
                        tab,
                        entry.deleted_at.is_some(),
                        !entry.changes.is_empty(),
                        entry.ghost,
                    )
                    && (*query == Query::default() || matches(query, &subject(**id, entry, query)))
            })
            .map(|(id, entry)| (last_at(entry.deleted_at, &entry.changes), *id))
            .collect::<Vec<_>>()
    });
    let total = ids.len();
    ids.sort_unstable_by_key(|&key| Reverse(key));
    if !newest {
        ids.reverse();
    }
    ids.truncate(shown(total, pages, page_size()));
    let rows = ids
        .into_iter()
        .filter_map(|(_, id)| {
            Some(Shown {
                id,
                entry: entry(id)?,
            })
        })
        .collect();
    (rows, total)
}

fn author_json(entry: &Entry) -> Option<Json> {
    entry
        .message
        .as_deref()
        .and_then(Json::parse)?
        .get("author")
}

fn named(author: Option<&Json>, entry: &Entry) -> String {
    let name = |key: &str| {
        author?
            .get(key)
            .and_then(|value| value.text())
            .filter(|text| !text.is_empty())
    };
    name("global_name")
        .or_else(|| name("username"))
        .or_else(|| {
            let author = entry.author?;
            NAMES.with_borrow(|names| names.users.get(&author).cloned())
        })
        .unwrap_or_else(|| "Someone".to_owned())
}

fn author_name(entry: &Entry) -> String {
    named(author_json(entry).as_ref(), entry)
}

fn avatar_url(author: Option<&Json>, entry: &Entry) -> String {
    let id = author
        .and_then(|author| author.get("id")?.unsigned())
        .or(entry.author);
    let hash = author
        .and_then(|author| author.get("avatar")?.text())
        .filter(|hash| {
            !hash.is_empty()
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        });
    match (id, hash) {
        (Some(id), Some(hash)) => {
            format!("https://cdn.discordapp.com/avatars/{id}/{hash}.png?size=80")
        }
        _ => format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (id.unwrap_or_default() >> 22) % DEFAULT_AVATARS
        ),
    }
}

async fn places(channels: &[u64]) {
    let missing = PLACES.with_borrow(|places| {
        channels
            .iter()
            .filter(|channel| !places.contains_key(channel))
            .copied()
            .collect::<HashSet<_>>()
    });
    if missing.is_empty() {
        return;
    }
    let marks = |count: usize| vec!["?"; count].join(",");
    let found = rows(
        format!(
            "SELECT k, json_extract(CAST(v AS TEXT), '$.name') FROM channels WHERE substr(k, 22) IN ({})",
            marks(missing.len())
        ),
        missing.iter().map(|channel| format!("{channel:020}")).collect(),
    )
    .await
    .iter()
    .filter_map(|row| {
        let (guild, channel) = cell_text(row.first())?.split_once(':').and_then(|(guild, channel)| {
            Some((guild.parse::<u64>().ok()?, channel.parse::<u64>().ok()?))
        })?;
        Some((channel, guild, cell_text(row.get(1))))
    })
    .collect::<Vec<_>>();
    let guilds = found
        .iter()
        .filter(|(_, guild, _)| *guild != 0)
        .map(|(_, guild, _)| *guild)
        .collect::<HashSet<_>>();
    let mut guild_names = HashMap::new();
    if !guilds.is_empty() {
        for row in rows(
            format!(
                "SELECT k, json_extract(CAST(v AS TEXT), '$.name') FROM guilds WHERE k IN ({})",
                marks(guilds.len())
            ),
            guilds.iter().map(|guild| format!("{guild:020}")).collect(),
        )
        .await
        {
            if let Some(guild) = cell_text(row.first()).and_then(|key| key.parse::<u64>().ok())
                && let Some(name) = cell_text(row.get(1))
            {
                guild_names.insert(guild, name);
            }
        }
    }
    PLACES.with_borrow_mut(|places| {
        if places.len() + found.len() > PLACES_LIMIT {
            places.clear();
        }
        for (channel, guild, name) in found {
            places.insert(
                channel,
                Spot {
                    channel: name,
                    server: guild_names.get(&guild).cloned(),
                    guild,
                },
            );
        }
    });
}

impl Spot {
    fn label(&self) -> Option<String> {
        match (self.guild, &self.channel, &self.server) {
            (0, name, _) => name.clone(),
            (_, Some(name), Some(server)) => Some(format!("#{name} in {server}")),
            (_, Some(name), None) => Some(format!("#{name}")),
            (_, None, Some(server)) => Some(server.clone()),
            (_, None, None) => Some("a server".to_owned()),
        }
    }
}

fn place(entry: &Entry, direct: &str) -> String {
    let known = entry
        .channel
        .and_then(|channel| PLACES.with_borrow(|places| places.get(&channel).map(Spot::label)));
    match known {
        Some(Some(place)) => place,
        None if entry.guild.is_some() => "a server".to_owned(),
        _ => direct.to_owned(),
    }
}

pub fn when(at: u64) -> String {
    times::shown_ms(at, times::TimeStyle::DateAndClock)
}

pub fn shown_text(entry: &Entry, text: &str) -> String {
    NAMES.with_borrow(|names| {
        markup::plain(
            text,
            &InGuild {
                names,
                guild: entry.guild,
            },
            now(),
        )
    })
}

pub fn pictured_text(entry: &Entry, text: &str) -> String {
    NAMES.with_borrow(|names| {
        markup::pictured(
            text,
            &InGuild {
                names,
                guild: entry.guild,
            },
            now(),
        )
    })
}

pub fn drawn_text(text: &str, style: TextStyle, color: Option<u32>) -> Option<Node> {
    let lines = text.lines().map(markup::pieces).collect::<Vec<_>>();
    let all = || lines.iter().flatten();
    let emoji = all()
        .filter(|piece| matches!(piece, Piece::Emoji { .. }))
        .count();
    if emoji == 0 || all().count() > PIECES {
        return hinted(&markup::unpictured(text), style, color, "message-body");
    }
    let alone = emoji <= LARGE_EMOJI
        && all().all(|piece| match piece {
            Piece::Text(text) => text.trim().is_empty(),
            Piece::Emoji { .. } => true,
        });
    let size = if alone { 48 } else { 22 };
    let column = create(
        Hook::Window,
        &Component::Column(stack(Space::None, Align::Start)),
    )?;
    for line in &lines {
        let row = create(
            Hook::Window,
            &Component::Row(stack(Space::None, Align::Center)),
        )?;
        for piece in line {
            let node = match *piece {
                Piece::Text(text) => hinted(text, style, color, "message-body")?,
                Piece::Emoji { id, animated } => {
                    let kind = if animated { "gif" } else { "png" };
                    create(
                        Hook::Window,
                        &Component::Image(Image {
                            url: format!(
                                "https://cdn.discordapp.com/emojis/{id}.{kind}?size={}",
                                size * 2
                            ),
                            width: size,
                            height: size,
                        }),
                    )?
                }
            };
            row.insert(&node, None);
        }
        column.insert(&row, None);
    }
    Some(column)
}

fn card_text(entry: &Entry) -> String {
    let mut left = entry
        .message
        .as_deref()
        .and_then(Json::parse)
        .and_then(|snapshot| snapshot.get("components"))
        .map_or_default(|components| components.items());
    left.reverse();
    let mut texts = Vec::new();
    while let Some(component) = left.pop() {
        if let Some(text) = component.get("content").and_then(|content| content.text()) {
            texts.push(text);
        }
        if let Some(inner) = component.get("components") {
            left.extend(inner.items().into_iter().rev());
        }
    }
    texts.join("\n")
}

fn learn(rows: &[Shown]) {
    let mut found = Names::default();
    for row in rows {
        if let Some(snapshot) = row.entry.message.as_deref().and_then(Json::parse) {
            names_in(&snapshot, &mut found);
        }
    }
    learn_names(found);
}

fn meta(entry: &Entry) -> String {
    let what = entry.deleted_at.map_or_else(
        || {
            let at = entry.changes.last().map_or(0, |change| change.at);
            format!("Edited {}", when(at))
        },
        |at| format!("Deleted {}", when(at)),
    );
    let ghost = if entry.ghost { " · Ghost ping" } else { "" };
    format!("{} · {what}{ghost}", place(entry, "Direct message"))
}

fn earlier(entry: &Entry) -> impl Iterator<Item = String> {
    entry.changes.iter().map(|change| {
        if change.removed {
            return format!("Removed {} ({})", change.text, when(change.at));
        }
        let earlier = pictured_text(entry, &change.text);
        let earlier = if earlier.trim().is_empty() {
            "(empty)"
        } else {
            &earlier
        };
        format!("{earlier} (edited {})", when(change.at))
    })
}

fn actions(index: u32, row: &Shown) -> Option<Node> {
    let bar = line(Space::None, false)?;
    let linked = link(row.id, &row.entry).is_some();
    let buttons = [
        (
            linked,
            "Jump To Message",
            JUMP_ICON,
            Hook::Jump(index),
            ButtonStyle::Secondary,
        ),
        (
            row.entry.author.is_some(),
            "Open user profile",
            PERSON_ICON,
            Hook::Profile(index),
            ButtonStyle::Secondary,
        ),
        (
            true,
            "Copy Content",
            COPY_ICON,
            Hook::CopyText(index),
            ButtonStyle::Secondary,
        ),
        (
            true,
            "More",
            MORE_ICON,
            Hook::MoreOf(index),
            ButtonStyle::Secondary,
        ),
        (
            true,
            "Delete Log",
            REMOVE_ICON,
            Hook::Forget(index),
            ButtonStyle::Danger,
        ),
    ];
    for (_, label, icon, tag, style) in buttons.into_iter().filter(|(fits, ..)| *fits) {
        bar.insert(&glyph(label, icon, tag, style)?, None);
    }
    Some(hint(bar, &["hover"]))
}

fn fitted(width: u64, height: u64) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let (mut wide, mut high) = (width.min(PICTURE_WIDTH), height);
    high = high * wide / width;
    if high > PICTURE_HEIGHT {
        wide = wide * PICTURE_HEIGHT / high;
        high = PICTURE_HEIGHT;
    }
    Some((
        u32::try_from(wide.max(1)).ok()?,
        u32::try_from(high.max(1)).ok()?,
    ))
}

fn pictures(snapshot: &Json) -> Vec<Node> {
    let list = |key: &str| snapshot.get(key).map_or_default(|list: Json| list.items());
    let embedded = list("embeds")
        .into_iter()
        .filter_map(|embed| embed.get("image").or_else(|| embed.get("thumbnail")));
    list("attachments")
        .into_iter()
        .filter(|file| {
            file.get("content_type")
                .and_then(|kind| kind.text())
                .is_some_and(|kind| kind.starts_with("image/"))
        })
        .filter(|file| {
            !file
                .get("filename")
                .and_then(|name| name.text())
                .is_some_and(|name| name.starts_with("SPOILER_"))
        })
        .chain(embedded)
        .filter_map(|picture| {
            let number = |key: &str| picture.get(key).and_then(|value| value.unsigned());
            let (width, height) = fitted(number("width")?, number("height")?)?;
            let url = ["proxy_url", "url"]
                .into_iter()
                .find_map(|key| picture.get(key)?.text())
                .filter(|url| DISCORD_FILES.iter().any(|host| url.starts_with(host)))?;
            create(
                Hook::Window,
                &Component::Image(Image { url, width, height }),
            )
        })
        .take(PICTURES)
        .collect()
}

fn embed_text(snapshot: &Json) -> Vec<String> {
    snapshot
        .get("embeds")
        .map_or_default(|embeds| embeds.items())
        .iter()
        .flat_map(|embed| {
            ["title", "description"]
                .into_iter()
                .filter_map(|key| embed.get(key)?.text())
                .filter(|text| !text.trim().is_empty())
        })
        .collect()
}

fn add_media(column: &Node, entry: &Entry) -> Option<()> {
    let Some(snapshot) = entry.message.as_deref().and_then(Json::parse) else {
        return Some(());
    };
    for text in embed_text(&snapshot) {
        column.insert(
            &drawn_text(&pictured_text(entry, &text), TextStyle::Muted, None)?,
            None,
        );
    }
    for picture in pictures(&snapshot) {
        column.insert(&picture, None);
    }
    Some(())
}

fn draw_row(index: u32, row: &Shown) -> Option<Node> {
    let entry = &row.entry;
    let author = author_json(entry);
    let message = hint(
        create(
            Hook::MoreOf(index),
            &Component::Row(Stack {
                gap: Space::Lg,
                align: Align::Start,
                wrap: false,
            }),
        )?,
        &["message", "right"],
    );
    if let Some(avatar) = create(
        Hook::Window,
        &Component::Image(Image {
            url: avatar_url(author.as_ref(), entry),
            width: AVATAR,
            height: AVATAR,
        }),
    ) {
        message.insert(&hint(avatar, &["round"]), None);
    }
    let column = create(
        Hook::Window,
        &Component::Column(Stack {
            gap: Space::None,
            align: Align::Start,
            wrap: false,
        }),
    )?;
    let head = line(Space::Sm, true)?;
    head.insert(
        &hinted(
            &named(author.as_ref(), entry),
            TextStyle::Body,
            None,
            "message-name",
        )?,
        None,
    );
    head.insert(
        &hinted(&meta(entry), TextStyle::Label, None, "message-time")?,
        None,
    );
    column.insert(&head, None);
    let text = if entry.content.trim().is_empty() {
        card_text(entry)
    } else {
        entry.content.clone()
    };
    let shown = pictured_text(entry, &text);
    let body = if shown.trim().is_empty() {
        "(no text)"
    } else {
        &shown
    };
    let color = entry.deleted_at.is_some().then_some(RED);
    column.insert(&drawn_text(body, TextStyle::Body, color)?, None);
    if !entry.attachments.is_empty() {
        let files = entry
            .attachments
            .iter()
            .map(|attachment| attachment.filename.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        column.insert(
            &hinted(
                &format!("Attached {files}"),
                TextStyle::Label,
                None,
                "message-time",
            )?,
            None,
        );
    }
    add_media(&column, entry)?;
    for version in earlier(entry) {
        column.insert(&drawn_text(&version, TextStyle::Muted, None)?, None);
    }
    message.insert(&column, None);
    message.insert(&actions(index, row)?, None);
    Some(message)
}

const fn empty_text(tab: Tab, searching: bool) -> &'static str {
    if searching {
        return "No logged messages match the search.";
    }
    match tab {
        Tab::All => "No deleted or edited messages yet.",
        Tab::Deleted => "No deleted messages yet.",
        Tab::Edited => "No edited messages yet.",
        Tab::GhostPings => "No ghost pings yet.",
    }
}

fn draw_list(tab: Tab, searching: bool, rows: &[Shown], more: bool) -> Option<Node> {
    let scroll = hint(
        create(
            Hook::Window,
            &Component::Scroll(Scroll {
                max_height: Some(LIST_HEIGHT),
                columns: 1,
            }),
        )?,
        &["list"],
    );
    if rows.is_empty() {
        let empty = hint(
            create(
                Hook::Window,
                &Component::Column(stack(Space::None, Align::Center)),
            )?,
            &["center"],
        );
        empty.insert(
            &hinted(
                empty_text(tab, searching),
                TextStyle::Muted,
                None,
                "text-sm",
            )?,
            None,
        );
        scroll.insert(&empty, None);
        return Some(scroll);
    }
    let list = create(
        Hook::Window,
        &Component::Column(stack(Space::None, Align::Stretch)),
    )?;
    for (index, row) in (0..).zip(rows) {
        list.insert(&draw_row(index, row)?, None);
    }
    scroll.insert(&list, None);
    if more {
        let pager = line(Space::Sm, false)?;
        pager.insert(
            &button("Load More", Hook::More, ButtonStyle::Secondary, false)?,
            None,
        );
        scroll.insert(&pager, None);
    }
    Some(scroll)
}

fn draw_body(
    tab: Tab,
    searching: bool,
    rows: &[Shown],
    more: bool,
    newest: bool,
    footer: &str,
) -> Option<Node> {
    let body = create(
        Hook::Window,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    body.insert(&draw_list(tab, searching, rows, more)?, None);
    body.insert(&create(Hook::Window, &Component::Divider)?, None);
    let foot = line(Space::Md, false)?;
    foot.insert(&hinted(footer, TextStyle::Muted, None, "text-sm")?, None);
    let sort = if newest {
        "Sort Oldest First"
    } else {
        "Sort Newest First"
    };
    foot.insert(
        &button(sort, Hook::Sort, ButtonStyle::Secondary, false)?,
        None,
    );
    if !rows.is_empty() {
        foot.insert(
            &button(
                "Clear Visible Logs",
                Hook::ClearVisible,
                ButtonStyle::Secondary,
                false,
            )?,
            None,
        );
    }
    foot.insert(
        &button("Clear All Logs", Hook::ClearLog, ButtonStyle::Danger, false)?,
        None,
    );
    body.insert(&foot, None);
    let files = line(Space::Md, true)?;
    for (label, tag) in [
        ("Save to File", Hook::SaveFile),
        ("Add from File", Hook::ReadFile),
    ] {
        files.insert(&button(label, tag, ButtonStyle::Secondary, false)?, None);
    }
    body.insert(&files, None);
    Some(body)
}

async fn redraw() {
    let Some((tab, query, pages, newest, footer)) = WINDOW.with_borrow(|window| {
        window.as_ref().map(|window| {
            (
                window.tab,
                window.query.clone(),
                window.pages,
                window.newest,
                window.footer.clone(),
            )
        })
    }) else {
        return;
    };
    let Some(front) = current_user() else {
        close();
        return;
    };
    let draw = DRAWS.get() + 1;
    DRAWS.set(draw);
    if query.asks(Key::Channel) || query.asks(Key::Server) {
        places(&logged_channels(front)).await;
    }
    let (rows, total) = listed(front, tab, &query, pages, newest);
    let channels = rows
        .iter()
        .filter_map(|row| row.entry.channel)
        .collect::<Vec<_>>();
    places(&channels).await;
    if DRAWS.get() != draw || current_user() != Some(front) {
        return;
    }
    learn(&rows);
    let searching = query != Query::default();
    let Some(body) = draw_body(tab, searching, &rows, total > rows.len(), newest, &footer) else {
        return;
    };
    WINDOW.with_borrow_mut(|window| {
        let Some(window) = window.as_mut() else {
            return;
        };
        window.root.remove(&window.body);
        window.root.insert(&body, None);
        window.body = body;
        window.rows = rows.iter().map(|row| row.id).collect();
    });
}

pub async fn ghost_banner(id: u64) {
    let Some(entry) = entry(id).filter(|entry| entry.ghost) else {
        return;
    };
    let front = current_user();
    if front.is_none() || entry.owner != front {
        return;
    }
    if let Some(channel) = entry.channel {
        places(&[channel]).await;
    }
    if current_user() != front {
        return;
    }
    let place = place(&entry, "a DM");
    let said = shown_text(&entry, &entry.content);
    let said = said.trim();
    let body = (!said.is_empty()).then(|| said.chars().take(BANNER_TEXT).collect::<String>());
    notify(
        &format!(
            "{} pinged you in {place} and deleted it",
            author_name(&entry)
        ),
        body.as_deref(),
        false,
    );
}
