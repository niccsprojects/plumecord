use std::cell::{Cell as Flag, RefCell};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::sunbird::plugin::host::{current_user, local_offset, now};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, Button, ButtonStyle, Component, Input, InputStyle, Mounted, Node, Select,
    SelectEntry, Space, Stack, Text, TextStyle, copy, mount, notify, open_page, toast,
};
use sunbird_sdk::Slot;

use crate::rules::{CAPS, PAGE, Query, Tab, in_tab, matches, parse_query, shown};
use crate::{
    Entry, Hook, InGuild, NAMES, Names, Options, STATE, add_menu_row, cell_text, confirm_clear,
    excluded_entry, has_history, kept_rows, last_at, learn_names, markup, names_in, remove, rows,
};

const TITLE: &str = "Message log";
const RED: u32 = 0x00F2_3F43;
const PLACES_LIMIT: usize = 1024;
const BANNER_TEXT: usize = 200;
const TABS: [(Tab, &str, &str); 4] = [
    (Tab::All, "all", "All"),
    (Tab::Deleted, "deleted", "Deleted"),
    (Tab::Edited, "edited", "Edited"),
    (Tab::GhostPings, "ghost", "Ghost pings"),
];

pub struct EntryPoints {
    _button: Option<Mounted>,
    _row: Option<Action>,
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
    footer: String,
    rows: Vec<u64>,
}

struct Shown {
    id: u64,
    entry: Entry,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static DRAWS: Flag<u64> = const { Flag::new(0) };
    static PLACES: RefCell<HashMap<u64, Option<String>>> = RefCell::new(HashMap::new());
}

pub fn entry_points() -> Result<EntryPoints, String> {
    let button = create(
        Hook::OpenLog,
        &Component::Button(Button {
            label: TITLE.to_owned(),
            icon: Some(Icon::Mana("ClipboardList".to_owned())),
            style: ButtonStyle::Icon,
            active: false,
            disabled: false,
        }),
    )
    .and_then(|node| {
        mount(Slot::HeaderActions.name(), &node)
            .inspect_err(|err| write(Level::Info, &format!("no header button ({err:?})")))
            .ok()
    });
    let row = add_menu_row(Hook::OpenLog, "Open Message Log", false);
    if button.is_none() && row.is_none() {
        return Err("This Discord build has no place for the Message log button".to_owned());
    }
    Ok(EntryPoints {
        _button: button,
        _row: row,
    })
}

fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component)
        .inspect_err(|err| write(Level::Warn, &format!("drawing the message log: {err:?}")))
        .ok()
}

const fn stack(gap: Space, align: Align) -> Stack {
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
    for (&(tab, ..), component) in TABS.iter().zip(tab_buttons(Tab::All)) {
        let node = create(Hook::Pick(tab), &component)?;
        bar.insert(&node, None);
        nodes.push(node);
    }
    root.insert(&bar, None);
    Some(Tabs::Buttons(nodes))
}

fn footer(front: u64) -> String {
    let (count, json) = kept_rows(front, &Options::load());
    let ending = if count == 1 { "" } else { "s" };
    let used = if count == 0 { 0 } else { json.len() };
    format!(
        "{count} message{ending}, {} of {}",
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

fn build(front: u64) -> Option<Window> {
    let root = create(
        Hook::Window,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    let tabs = tabs(&root)?;
    let search = create(
        Hook::Search,
        &Component::Input(Input {
            initial: String::new(),
            placeholder: "Search, or narrow with from:<user id> in:<channel id> server:<server id>"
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
        tab: Tab::All,
        query: Query::default(),
        pages: 1,
        footer: footer(front),
        rows: Vec::new(),
    })
}

pub async fn open() {
    close();
    let Some(front) = current_user() else {
        toast("Couldn't tell which account is signed in");
        return;
    };
    let Some(window) = build(front) else {
        toast("Couldn't open the message log");
        return;
    };
    WINDOW.set(Some(window));
    redraw().await;
}

pub fn close() {
    WINDOW.set(None);
}

pub async fn refresh() {
    let Some(front) = current_user() else {
        close();
        return;
    };
    let footer = footer(front);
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
        (Hook::OpenLog, UiEvent::Press) => open().await,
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
        (Hook::ClearLog, UiEvent::Press) => {
            confirm_clear().await;
            refresh().await;
        }
        (Hook::CopyText(row), UiEvent::Press) => {
            if let Some(entry) = row_id(row).and_then(entry) {
                copy(&entry.content);
                toast("Copied the text");
            }
        }
        (Hook::CopyLink(row), UiEvent::Press) => {
            if let Some(link) = row_id(row).and_then(|id| link(id, &entry(id)?)) {
                copy(&link);
                toast("Copied the link");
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

fn searchable(entry: &Entry) -> String {
    let mut text = entry.content.clone();
    for change in &entry.changes {
        text.push('\n');
        text.push_str(&change.text);
    }
    text
}

fn listed(front: u64, tab: Tab, query: &Query, pages: usize) -> (Vec<Shown>, usize) {
    let options = Options::load();
    let mut ids = STATE.with_borrow(|state| {
        state
            .seen
            .iter()
            .filter(|(_, entry)| {
                entry.owner == Some(front)
                    && has_history(entry)
                    && !excluded_entry(&options, entry, Some(front))
                    && in_tab(
                        tab,
                        entry.deleted_at.is_some(),
                        !entry.changes.is_empty(),
                        entry.ghost,
                    )
                    && matches(
                        query,
                        &searchable(entry),
                        entry.author,
                        entry.channel,
                        entry.guild,
                    )
            })
            .map(|(id, entry)| (last_at(entry.deleted_at, &entry.changes), *id))
            .collect::<Vec<_>>()
    });
    let total = ids.len();
    ids.sort_unstable_by_key(|&key| Reverse(key));
    ids.truncate(shown(total, pages));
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

fn author_name(entry: &Entry) -> String {
    let named = entry
        .message
        .as_deref()
        .and_then(Json::parse)
        .and_then(|snapshot| {
            let author = snapshot.get("author")?;
            let name = |key: &str| {
                author
                    .get(key)
                    .and_then(|value| value.text())
                    .filter(|text| !text.is_empty())
            };
            name("global_name").or_else(|| name("username"))
        });
    named
        .or_else(|| {
            let author = entry.author?;
            NAMES.with_borrow(|names| names.users.get(&author).cloned())
        })
        .unwrap_or_else(|| "Someone".to_owned())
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
            let place = match (guild, name, guild_names.get(&guild)) {
                (0, name, _) => name,
                (_, Some(name), Some(server)) => Some(format!("#{name} in {server}")),
                (_, Some(name), None) => Some(format!("#{name}")),
                (_, None, Some(server)) => Some(server.clone()),
                (_, None, None) => Some("a server".to_owned()),
            };
            places.insert(channel, place);
        }
    });
}

fn place(entry: &Entry, direct: &str) -> String {
    let known = entry
        .channel
        .and_then(|channel| PLACES.with_borrow(|places| places.get(&channel).cloned()));
    match known {
        Some(Some(place)) => place,
        None if entry.guild.is_some() => "a server".to_owned(),
        _ => direct.to_owned(),
    }
}

fn when(at: u64) -> String {
    let offset = i64::from(local_offset(at).unwrap_or(0));
    let seconds = i64::try_from(at / 1000).unwrap_or(0) + offset;
    let (year, month, day) = markup::civil(seconds.div_euclid(86_400));
    let minutes = seconds.rem_euclid(86_400) / 60;
    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}

fn shown_text(entry: &Entry, text: &str) -> String {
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

fn learn(rows: &[Shown]) {
    let mut found = Names::default();
    for row in rows {
        if let Some(snapshot) = row.entry.message.as_deref().and_then(Json::parse) {
            names_in(&snapshot, &mut found);
        }
    }
    learn_names(found);
}

fn heading(entry: &Entry) -> String {
    let what = entry.deleted_at.map_or_else(
        || {
            let at = entry.changes.last().map_or(0, |change| change.at);
            format!("Edited {}", when(at))
        },
        |at| format!("Deleted {}", when(at)),
    );
    let ghost = if entry.ghost { " · Ghost ping" } else { "" };
    format!(
        "{} · {} · {what}{ghost}",
        author_name(entry),
        place(entry, "Direct message")
    )
}

fn draw_row(index: u32, row: &Shown) -> Option<Node> {
    let entry = &row.entry;
    let column = create(
        Hook::Window,
        &Component::Column(stack(Space::Xs, Align::Stretch)),
    )?;
    column.insert(&text(&heading(entry), TextStyle::Label, None)?, None);
    let shown = shown_text(entry, &entry.content);
    let body = if shown.trim().is_empty() {
        "(no text)"
    } else {
        &shown
    };
    let color = entry.deleted_at.is_some().then_some(RED);
    column.insert(&text(body, TextStyle::Body, color)?, None);
    if !entry.attachments.is_empty() {
        let files = entry
            .attachments
            .iter()
            .map(|attachment| attachment.filename.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        column.insert(
            &text(&format!("Attached {files}"), TextStyle::Muted, None)?,
            None,
        );
    }
    for change in &entry.changes {
        let line = if change.removed {
            format!("Removed {} · {}", change.text, when(change.at))
        } else {
            let earlier = shown_text(entry, &change.text);
            let earlier = if earlier.trim().is_empty() {
                "(empty)"
            } else {
                &earlier
            };
            format!("{earlier} · edited {}", when(change.at))
        };
        column.insert(&text(&line, TextStyle::Muted, None)?, None);
    }
    let actions = create(
        Hook::Window,
        &Component::Row(stack(Space::Sm, Align::Center)),
    )?;
    for (label, tag, style) in [
        ("Copy text", Hook::CopyText(index), ButtonStyle::Secondary),
        ("Copy link", Hook::CopyLink(index), ButtonStyle::Secondary),
        ("Remove", Hook::Forget(index), ButtonStyle::Danger),
    ] {
        if tag == Hook::CopyLink(index) && link(row.id, entry).is_none() {
            continue;
        }
        actions.insert(&button(label, tag, style, false)?, None);
    }
    column.insert(&actions, None);
    Some(column)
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

fn draw_body(tab: Tab, searching: bool, rows: &[Shown], more: bool, footer: &str) -> Option<Node> {
    let body = create(
        Hook::Window,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    if rows.is_empty() {
        body.insert(
            &text(empty_text(tab, searching), TextStyle::Muted, None)?,
            None,
        );
    }
    for (index, row) in (0..).zip(rows) {
        body.insert(&draw_row(index, row)?, None);
        body.insert(&create(Hook::Window, &Component::Divider)?, None);
    }
    if more {
        body.insert(
            &button(
                &format!("Show {PAGE} more"),
                Hook::More,
                ButtonStyle::Secondary,
                false,
            )?,
            None,
        );
    }
    let foot = create(
        Hook::Window,
        &Component::Row(stack(Space::Sm, Align::Center)),
    )?;
    foot.insert(&text(footer, TextStyle::Muted, None)?, None);
    foot.insert(
        &button("Clear log", Hook::ClearLog, ButtonStyle::Danger, false)?,
        None,
    );
    body.insert(&foot, None);
    Some(body)
}

async fn redraw() {
    let Some((tab, query, pages, footer)) = WINDOW.with_borrow(|window| {
        window.as_ref().map(|window| {
            (
                window.tab,
                window.query.clone(),
                window.pages,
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
    let (rows, total) = listed(front, tab, &query, pages);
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
    let Some(body) = draw_body(tab, searching, &rows, total > rows.len(), &footer) else {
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
