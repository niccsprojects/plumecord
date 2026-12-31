use std::cell::{Cell, RefCell};

use plumecord_sdk::{AccountScope, in_front, quoted};

use crate::folders::{self, Folder};
use crate::nodes::{button, column, create, folder_tile, muted, row, scroll, text};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, ButtonStyle, Dialog, DialogSize, MenuTarget, MessageAction, Mounted, Node,
    Space, TextStyle, add_menu_action, mount, open_dialog, toast,
};
use crate::{Hook, json, parts, rows};

const NO_LIST: &str = "the server list was not found in this Discord version";
const NO_MENU: &str = "the menu on a server was not found in this Discord version";
const TITLE: &str = "Hidden servers";
const TOLD: &str = "Hidden only on this PC. A new mention brings one back until you read it";
const HEIGHT: u32 = 420;
const ICON: u32 = 40;
const SOON_MS: u32 = 1000;
const LATER_MS: u32 = 4000;
const NOT_COUNTED: u64 = u64::MAX;

const MENTIONS: &str = "SELECT s.value, \
    sum(coalesce(json_extract(CAST(r.v AS TEXT), '$.mention_count'), 0)) \
    FROM json_each(?) s \
    JOIN channels c ON c.k >= printf('%020d:', s.value) AND c.k < printf('%020d;', s.value) \
    JOIN read_states r ON r.k = substr(c.k, -20) GROUP BY 1";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Server(u64),
    Folder(u64),
}

struct Entry {
    place: Place,
    seen: u64,
    back: bool,
}

#[derive(Default)]
struct Hidden {
    read: bool,
    entries: Vec<Entry>,
}

pub struct Hooks {
    _list: Switch,
    _rows: [Action; 2],
    _events: Vec<Subscription>,
}

struct Open {
    _page: Mounted,
    root: Node,
    list: Option<Node>,
    shown: Vec<Place>,
}

thread_local! {
    static HIDDEN: RefCell<AccountScope<Hidden>> = const { RefCell::new(AccountScope::new()) };
    static SWITCHES: RefCell<Vec<(Place, Switch)>> = const { RefCell::new(Vec::new()) };
    static BUTTON: RefCell<Option<(String, Mounted, Node)>> = const { RefCell::new(None) };
    static LISTENING: RefCell<Vec<(u64, Subscription)>> = const { RefCell::new(Vec::new()) };
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static TURN: Cell<u32> = const { Cell::new(0) };
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static AGAIN: Cell<bool> = const { Cell::new(false) };
}

impl Place {
    fn switch(self) -> String {
        match self {
            Self::Server(id) => format!("hide-server-{id}"),
            Self::Folder(id) => format!("hide-folder-{id}"),
        }
    }

    fn servers(self, folders: &[Folder]) -> &[u64] {
        match self {
            Self::Server(_) => &[],
            Self::Folder(id) => folders
                .iter()
                .find(|folder| folder.id == id)
                .map_or(&[], |folder| &folder.servers),
        }
    }
}

fn key(user: u64) -> String {
    format!("hiddenServers:{user}")
}

fn load(text: &str) -> Vec<Entry> {
    text.split(',')
        .filter_map(|entry| {
            let mut parts = entry.split(':');
            let (kind, id, seen) = (parts.next()?, parts.next()?, parts.next()?);
            let id = id.parse().ok()?;
            Some(Entry {
                place: match kind {
                    "server" => Place::Server(id),
                    "folder" => Place::Folder(id),
                    _ => return None,
                },
                seen: seen.parse().ok()?,
                back: false,
            })
        })
        .collect()
}

fn save(user: u64, hidden: &Hidden) {
    let text = hidden
        .entries
        .iter()
        .map(|entry| match entry.place {
            Place::Server(id) => format!("server:{id}:{}", entry.seen),
            Place::Folder(id) => format!("folder:{id}:{}", entry.seen),
        })
        .collect::<Vec<_>>()
        .join(",");
    if text.is_empty() {
        storage::delete(&key(user));
    } else if storage::set(&key(user), &quoted(&text)).is_err() {
        write(Level::Warn, "hidden servers: the list was not saved");
        toast("Couldn't save your hidden servers");
    }
}

fn hidden<R>(work: impl FnOnce(u64, &mut Hidden) -> R) -> Option<R> {
    HIDDEN.with_borrow_mut(|scope| {
        scope.with_front(current_user(), |user, hidden| {
            if !hidden.read {
                hidden.read = true;
                hidden.entries = storage::get(&key(user))
                    .and_then(|text| Json::parse(&text)?.text())
                    .map_or_default(|text| load(&text));
            }
            work(user, hidden)
        })
    })
}

pub fn hooks() -> Result<Hooks, String> {
    let list = take(&Place::Server(0).switch()).map_err(|_| NO_LIST.to_owned())?;
    let row = |label| MessageAction {
        conditional: false,
        ..rows::row(label, Some("EyeSlash"))
    };
    let server = add_menu_action(
        Hook::HideServer.into(),
        MenuTarget::Guild,
        &row("Hide Server"),
    );
    let rows = [
        server.map_err(|_| NO_MENU.to_owned())?,
        folders::menu_row(Hook::HideFolder, &row("Hide Folder"))?,
    ];
    let events = [
        (Hook::Read, "MESSAGE_ACK"),
        (Hook::Ready, "READY_SUPPLEMENTAL"),
        (Hook::Left, "GUILD_DELETE"),
    ];
    let events = events
        .into_iter()
        .filter_map(|(hook, event)| listen(hook, event, None))
        .collect();
    Ok(Hooks {
        _list: list,
        _rows: rows,
        _events: events,
    })
}

fn listen(hook: Hook, event: &str, guild: Option<u64>) -> Option<Subscription> {
    let filter = Filter {
        guild,
        ..Filter::default()
    };
    subscribe(hook.into(), &in_front(event), filter)
        .inspect_err(|err| {
            write(
                Level::Warn,
                &format!("hidden servers: no {event} ({})", err.name()),
            );
        })
        .ok()
}

pub fn start() {
    RUNNING.set(true);
    apply();
}

pub fn stop() {
    RUNNING.set(false);
    TURN.set(TURN.get().wrapping_add(1));
    COUNTING.set(false);
    OPEN.take();
    BUTTON.take();
    LISTENING.take();
    SWITCHES.take();
}

fn label(entries: &[Entry]) -> Option<String> {
    let folders = entries
        .iter()
        .filter(|entry| matches!(entry.place, Place::Folder(_)))
        .count();
    Some(match (entries.len(), folders) {
        (0, _) => return None,
        (1, 0) => "1 hidden server".to_owned(),
        (1, _) => "1 hidden folder".to_owned(),
        (count, 0) => format!("{count} hidden servers"),
        (count, folders) if count == folders => format!("{count} hidden folders"),
        (count, _) => format!("{count} hidden servers and folders"),
    })
}

fn apply() {
    if !RUNNING.get() {
        return;
    }
    let (gone, label) = hidden(|_, hidden| {
        let gone = hidden
            .entries
            .iter()
            .filter(|entry| !entry.back)
            .map(|entry| entry.place)
            .collect::<Vec<_>>();
        (gone, label(&hidden.entries))
    })
    .unwrap_or_default();
    if !draw_button(label) {
        SWITCHES.take();
        return;
    }
    SWITCHES.with_borrow_mut(|switches| {
        switches.retain(|(place, _)| gone.contains(place));
        for place in gone {
            if switches.iter().any(|(held, _)| *held == place) {
                continue;
            }
            match take(&place.switch()) {
                Ok(switch) => switches.push((place, switch)),
                Err(err) => write(Level::Warn, &format!("hidden servers: {}", err.name())),
            }
        }
    });
}

fn draw_button(label: Option<String>) -> bool {
    let Some(label) = label else {
        BUTTON.take();
        return true;
    };
    let shown = parts::glyph(&label, Icon::Mana("EyeSlash".to_owned()), ButtonStyle::Icon);
    BUTTON.with_borrow_mut(|button| {
        if let Some((before, _, node)) = button {
            if *before != label && node.update(&shown).is_ok() {
                *before = label;
            }
            return true;
        }
        let drawn = create(Hook::HiddenButton, &shown)
            .and_then(|node| Some((mount("server-list-end", &node).ok()?, node)));
        let Some((mounted, node)) = drawn else {
            write(
                Level::Warn,
                "hidden servers: no button to bring them back, so none are hidden",
            );
            return false;
        };
        *button = Some((label, mounted, node));
        true
    })
}

pub async fn hide(place: Place) {
    hidden(|user, hidden| {
        hidden.entries.retain(|entry| entry.place != place);
        hidden.entries.push(Entry {
            place,
            seen: NOT_COUNTED,
            back: false,
        });
        save(user, hidden);
    });
    apply();
    refresh().await;
}

pub async fn refresh() {
    let user = current_user();
    if !RUNNING.get() || hidden(|_, hidden| hidden.entries.is_empty()) != Some(false) {
        LISTENING.take();
        apply();
        return;
    }
    let folders = folders::all()
        .await
        .inspect_err(|err| write(Level::Warn, &format!("hidden servers: {err}")))
        .ok();
    let mut servers = hidden(|_, hidden| {
        let mut servers = Vec::new();
        for entry in &hidden.entries {
            if let Place::Server(id) = entry.place {
                servers.push(id);
            }
            servers.extend(entry.place.servers(folders.as_deref().unwrap_or_default()));
        }
        servers
    })
    .unwrap_or_default();
    servers.sort_unstable();
    servers.dedup();
    let counted = mentions(&servers).await;
    if !RUNNING.get() || current_user() != user {
        return;
    }
    LISTENING.with_borrow_mut(|listening| {
        listening.retain(|(server, _)| folders.is_none() || servers.contains(server));
        for server in servers {
            if !listening.iter().any(|(held, _)| *held == server)
                && let Some(events) = listen(Hook::Mention, "MESSAGE_CREATE", Some(server))
            {
                listening.push((server, events));
            }
        }
    });
    if let Some(counted) = counted {
        weigh(&counted, folders.as_deref());
    }
    apply();
}

fn weigh(counted: &[(u64, u64)], folders: Option<&[Folder]>) {
    let count = |server: u64| {
        counted
            .iter()
            .find_map(|(id, count)| (*id == server).then_some(*count))
            .unwrap_or_default()
    };
    hidden(|user, hidden| {
        let mut lower = false;
        for entry in &mut hidden.entries {
            let now = match (entry.place, folders) {
                (Place::Server(id), _) => count(id),
                (place @ Place::Folder(_), folders) => {
                    let servers = place.servers(folders.unwrap_or_default());
                    if servers.is_empty() {
                        continue;
                    }
                    servers.iter().map(|&id| count(id)).sum()
                }
            };
            if now < entry.seen {
                entry.seen = now;
                lower = true;
            }
            entry.back = now > entry.seen;
        }
        if lower {
            save(user, hidden);
        }
    });
}

async fn mentions(servers: &[u64]) -> Option<Vec<(u64, u64)>> {
    let found = sql(MENTIONS.to_owned(), vec![format!("{servers:?}")])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("hidden servers: mentions: {err}")))
        .ok()?;
    let counted = found.rows.iter().filter_map(|row| match row.as_slice() {
        [Field::Integer(server), Field::Integer(count)] => {
            Some((u64::try_from(*server).ok()?, u64::try_from(*count).ok()?))
        }
        _ => None,
    });
    Some(counted.collect())
}

fn may_mention_me(payload: &Payload) -> bool {
    let message = payload.json();
    let me = current_user();
    json::flag(&message, "mention_everyone")
        || !json::items(&message, "mention_roles").is_empty()
        || json::items(&message, "mentions")
            .iter()
            .any(|user| json::unsigned(user, "id") == me)
}

async fn left(server: &Json) {
    let Some(place) = json::unsigned(server, "id").map(Place::Server) else {
        return;
    };
    let known = hidden(|_, hidden| hidden.entries.iter().any(|entry| entry.place == place));
    if known == Some(true) && !json::flag(server, "unavailable") {
        show(&[place]).await;
    }
}

pub async fn heard(tag: Hook, payload: &Payload) {
    if tag == Hook::Left {
        left(&payload.json()).await;
        return;
    }
    let matters = match tag {
        Hook::Mention => may_mention_me(payload),
        Hook::Read => {
            hidden(|_, hidden| {
                hidden
                    .entries
                    .iter()
                    .any(|entry| entry.back || entry.seen > 0)
            }) == Some(true)
        }
        _ => true,
    };
    if !matters {
        return;
    }
    AGAIN.set(true);
    if COUNTING.replace(true) {
        return;
    }
    let turn = TURN.get();
    while AGAIN.replace(false) {
        for wait in [SOON_MS, LATER_MS] {
            sleep(wait).await;
            if TURN.get() != turn {
                return;
            }
            refresh().await;
            if TURN.get() != turn {
                return;
            }
        }
    }
    COUNTING.set(false);
}

pub fn close() {
    OPEN.take();
}

pub async fn open() {
    close();
    let Some(root) = create(
        Hook::HiddenWindow,
        &parts::column(Space::Md, Align::Stretch),
    ) else {
        return;
    };
    let dialog = Dialog {
        title: TITLE.to_owned(),
        subtitle: Some(TOLD.to_owned()),
        size: DialogSize::Small,
    };
    let footer = || {
        let footer = row(Space::Sm)?;
        footer.insert(
            &button("Show All", ButtonStyle::Secondary, Hook::ShowAll)?,
            None,
        );
        footer.insert(
            &button("Done", ButtonStyle::Primary, Hook::HiddenDone)?,
            None,
        );
        Some(footer)
    };
    let Some(page) = footer().and_then(|footer| open_dialog(&dialog, &root, Some(&footer)).ok())
    else {
        toast("Couldn't open your hidden servers");
        return;
    };
    OPEN.set(Some(Open {
        _page: page,
        root,
        list: None,
        shown: Vec::new(),
    }));
    redraw().await;
}

async fn redraw() {
    let user = current_user();
    let folders = folders::all().await.unwrap_or_default();
    let names = folders::names().await.unwrap_or_default();
    if current_user() != user {
        return;
    }
    let entries = hidden(|_, hidden| {
        hidden
            .entries
            .iter()
            .map(|entry| (entry.place, entry.back))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if entries.is_empty() {
        close();
        return;
    }
    OPEN.with_borrow_mut(|open| {
        let open = open.as_mut()?;
        let list = scroll(Some(HEIGHT), 1, "row")?;
        for (index, &(place, back)) in entries.iter().enumerate() {
            list.insert(&line(index, place, back, &folders, &names)?, None);
        }
        if let Some(old) = open.list.take() {
            open.root.remove(&old);
        }
        open.root.insert(&list, None);
        open.list = Some(list);
        open.shown = entries.iter().map(|(place, _)| *place).collect();
        Some(())
    });
}

fn line(
    index: usize,
    place: Place,
    back: bool,
    folders: &[Folder],
    names: &[(u64, String)],
) -> Option<Node> {
    let line = parts::hint(row(Space::Md)?, &["row"]);
    let (picture, name, about) = match place {
        Place::Server(id) => {
            let inside = folders
                .iter()
                .find(|folder| folder.servers.contains(&id))
                .map(|folder| format!("In {}", folder.title(names)));
            (
                Node::create_server_icon(Hook::Part.into(), id, ICON).ok(),
                folders::name_of(names, id)
                    .unwrap_or("A server you left")
                    .to_owned(),
                inside,
            )
        }
        Place::Folder(id) => {
            let folder = folders.iter().find(|folder| folder.id == id);
            let count = folder.map_or(0, |folder| folder.servers.len());
            (
                folder_tile(&["letters", "small"]),
                folder.map_or_else(
                    || "A folder that is gone".to_owned(),
                    |folder| folder.title(names),
                ),
                Some(match count {
                    0 => "Folder".to_owned(),
                    1 => "Folder with 1 server".to_owned(),
                    count => format!("Folder with {count} servers"),
                }),
            )
        }
    };
    if let Some(picture) = picture {
        line.insert(&picture, None);
    }
    let words = column(Space::Xs)?;
    words.insert(&text(&name, TextStyle::Body, &["row"])?, None);
    let about = if back {
        Some("In the list until you read the mention".to_owned())
    } else {
        about
    };
    if let Some(about) = about {
        words.insert(&muted(&about)?, None);
    }
    line.insert(&words, None);
    let show = Hook::Pick(u32::try_from(index).ok()?);
    line.insert(&button("Show", ButtonStyle::Secondary, show)?, None);
    Some(line)
}

async fn show(places: &[Place]) {
    hidden(|user, hidden| {
        hidden
            .entries
            .retain(|entry| !places.contains(&entry.place));
        save(user, hidden);
    });
    refresh().await;
    redraw().await;
}

pub async fn pressed(tag: Hook) {
    let shown = OPEN.with_borrow(|open| open.as_ref().map_or_default(|open| open.shown.clone()));
    match tag {
        Hook::ShowAll => {
            show(&shown).await;
            close();
        }
        Hook::Pick(index) => {
            let place = usize::try_from(index)
                .ok()
                .and_then(|index| shown.get(index).copied());
            if let Some(place) = place {
                show(&[place]).await;
            }
        }
        _ => close(),
    }
}
