use std::cell::RefCell;

use plumecord_sdk::{AccountScope, quoted};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::nodes::{button, column, create, folder_tile, muted, row, scroll, text};
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::sounds::import_file;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{
    Action, Align, Button, ButtonStyle, Component, Dialog, DialogSize, Image, MessageAction,
    Mounted, Node, Space, TextStyle, open_dialog, set_folder_icon, toast,
};
use crate::{Hook, Toggle, folders, is_on, parts, rows};

const KEYS: &str = "folderIcons:";
const EMOJI: &str = "plumecord:emoji/";
const PICTURE: &str = "sunbird/pictures/folder-";
const NO_ICONS: &str =
    "the folder icons were not found in this Discord version, so they stay as they are";
const PICK: &str = "plumecord:folder-picture";
const TITLE: &str = "Folder icon";
const TOLD: &str = "Only you see it, on this PC";
const PREVIEW: u32 = 48;
const COLUMNS: u8 = 8;
const NO_FOLDER: u64 = 0;

const EMOJIS: [&str; 40] = [
    "🎮", "🕹️", "🎲", "🏆", "⚔️", "🎧", "🎵", "🎸", "🎬", "📺", "📷", "🎨", "✏️", "📚", "🎓", "🔬",
    "💻", "🤖", "🔧", "💼", "💰", "🏠", "👥", "❤️", "⭐", "🔥", "⚡", "🌙", "🌈", "🌍", "🌸", "🍕",
    "☕", "🐱", "🐶", "🦊", "🐸", "🚀", "🚗", "👻",
];

#[derive(Default)]
struct Icons {
    read: bool,
    set: Vec<(u64, String)>,
}

struct Open {
    _page: Mounted,
    root: Node,
    footer: Node,
    folder: u64,
    title: String,
    user: Option<u64>,
    head: Node,
    emoji: Node,
    typed: Node,
    grid: Option<Node>,
    ends: Vec<Node>,
}

thread_local! {
    static ICONS: RefCell<AccountScope<Icons>> = const { RefCell::new(AccountScope::new()) };
    static SHOWN: RefCell<Vec<(u64, String, Mounted)>> = const { RefCell::new(Vec::new()) };
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

fn key(user: u64) -> String {
    format!("{KEYS}{user}")
}

fn saved(key: &str) -> Vec<(u64, String)> {
    storage::get(key)
        .and_then(|text| Json::parse(&text)?.text())
        .map_or_default(|text| {
            text.lines()
                .filter_map(|line| {
                    let (folder, address) = line.split_once('=')?;
                    Some((folder.parse().ok()?, address.to_owned()))
                })
                .collect()
        })
}

fn icons<R>(work: impl FnOnce(u64, &mut Icons) -> R) -> Option<R> {
    ICONS.with_borrow_mut(|scope| {
        scope.with_front(current_user(), |user, icons| {
            if !icons.read {
                icons.read = true;
                icons.set = saved(&key(user));
            }
            work(user, icons)
        })
    })
}

fn icon_of(folder: u64) -> Option<String> {
    icons(|_, icons| {
        icons
            .set
            .iter()
            .find_map(|(id, address)| (*id == folder).then(|| address.clone()))
    })
    .flatten()
}

pub fn menu_row() -> Result<Action, String> {
    set_folder_icon(NO_FOLDER, &format!("{EMOJI}{}", EMOJIS[0]))
        .map_err(|_| NO_ICONS.to_owned())?;
    let row = MessageAction {
        conditional: false,
        ..rows::row("Change Icon", Some("Image"))
    };
    folders::menu_row(Hook::FolderIcon, &row)
}

pub fn start() {
    let wanted = icons(|_, icons| icons.set.clone()).unwrap_or_default();
    SHOWN.with_borrow_mut(|shown| {
        shown.retain(|(folder, address, _)| {
            wanted
                .iter()
                .any(|(id, wanted)| id == folder && wanted == address)
        });
        for (folder, address) in wanted {
            if shown.iter().any(|(held, ..)| *held == folder) {
                continue;
            }
            match set_folder_icon(folder, &address) {
                Ok(mounted) => shown.push((folder, address, mounted)),
                Err(err) => write(Level::Warn, &format!("folder icons: {}", err.name())),
            }
        }
    });
}

pub fn stop() {
    close();
    SHOWN.take();
}

pub fn close() {
    OPEN.take();
}

pub fn is_open() -> bool {
    OPEN.with_borrow(Option::is_some)
}

fn forget_unused(address: &str) {
    if !address.starts_with(PICTURE) {
        return;
    }
    let used = storage::keys()
        .iter()
        .filter(|key| key.starts_with(KEYS))
        .any(|key| saved(key).iter().any(|(_, held)| held == address));
    if !used {
        storage::delete(address);
    }
}

fn change(folder: u64, address: Option<String>) {
    let before = icon_of(folder);
    if before == address {
        return;
    }
    let kept = icons(|user, icons| {
        icons.set.retain(|(id, _)| *id != folder);
        icons.set.extend(address.map(|address| (folder, address)));
        let text = icons
            .set
            .iter()
            .map(|(id, address)| format!("{id}={address}"))
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            storage::delete(&key(user));
            return true;
        }
        storage::set(&key(user), &quoted(&text)).is_ok()
    });
    start();
    if kept == Some(true) {
        if let Some(before) = before {
            forget_unused(&before);
        }
    } else {
        write(Level::Warn, "folder icons: the icon was not saved");
        toast("Couldn't save the icon");
    }
    redraw();
}

pub async fn open(folder: u64) {
    close();
    let user = current_user();
    let all = folders::all()
        .await
        .inspect_err(|err| write(Level::Warn, &format!("folder icons: {err}")))
        .unwrap_or_default();
    let names = folders::names().await.unwrap_or_default();
    if current_user() != user || !is_on(Toggle::CustomFolderIcons) {
        return;
    }
    let title = all
        .iter()
        .find(|known| known.id == folder)
        .map_or_else(|| "Folder".to_owned(), |known| known.title(&names));
    let Some(open) = build(folder, title, user) else {
        toast("Couldn't open the folder icon");
        return;
    };
    OPEN.set(Some(open));
    redraw();
}

fn build(folder: u64, title: String, user: Option<u64>) -> Option<Open> {
    let root = create(Hook::IconWindow, &parts::column(Space::Lg, Align::Stretch))?;
    let head = column(Space::None)?;
    root.insert(&head, None);
    let picture = row(Space::Md)?;
    let words = column(Space::Xs)?;
    words.insert(&text("Picture", TextStyle::Body, &["row"])?, None);
    words.insert(&muted("PNG, JPEG, GIF or WebP")?, None);
    picture.insert(&words, None);
    picture.insert(
        &button("Choose a Picture", ButtonStyle::Secondary, Hook::IconFile)?,
        None,
    );
    root.insert(&picture, None);
    root.insert(&create(Hook::Part, &Component::Divider)?, None);
    let emoji = column(Space::Sm)?;
    emoji.insert(&text("Emoji", TextStyle::Body, &["row"])?, None);
    let typed = typed_field()?;
    emoji.insert(&typed, None);
    root.insert(&emoji, None);
    let footer = row(Space::Sm)?;
    let dialog = Dialog {
        title: TITLE.to_owned(),
        subtitle: Some(TOLD.to_owned()),
        size: DialogSize::Small,
    };
    let page = open_dialog(&dialog, &root, Some(&footer)).ok()?;
    Some(Open {
        _page: page,
        root,
        footer,
        folder,
        title,
        user,
        head,
        emoji,
        typed,
        grid: None,
        ends: Vec::new(),
    })
}

fn typed_field() -> Option<Node> {
    create(Hook::IconTyped, &parts::field("", "Paste any emoji"))
        .map(|field| parts::hint(field, &["focus"]))
}

fn empty_field() {
    OPEN.with_borrow_mut(|open| {
        let open = open.as_mut()?;
        let typed = typed_field()?;
        open.emoji.remove(&open.typed);
        open.emoji.insert(&typed, None);
        open.typed = typed;
        Some(())
    });
}

fn draw_head(title: &str, icon: Option<&str>) -> Option<Node> {
    let line = row(Space::Md)?;
    let (shown, about) = match icon.map(|icon| (icon, icon.strip_prefix(EMOJI))) {
        None => (folder_tile(&["letters"]), "No icon of your own yet"),
        Some((_, Some(emoji))) => (
            text(emoji, TextStyle::Body, &["letters"]),
            "Shows your emoji while it is closed",
        ),
        Some((address, None)) => {
            let picture = Component::Image(Image {
                url: address.to_owned(),
                width: PREVIEW,
                height: PREVIEW,
            });
            (
                create(Hook::Part, &picture),
                "Shows your picture while it is closed",
            )
        }
    };
    line.insert(&shown?, None);
    let words = column(Space::Xs)?;
    words.insert(&text(title, TextStyle::Heading, &[])?, None);
    words.insert(&muted(about)?, None);
    line.insert(&words, None);
    Some(line)
}

fn draw_grid(icon: Option<&str>) -> Option<Node> {
    let grid = scroll(None, COLUMNS, "even")?;
    let picked = icon.and_then(|icon| icon.strip_prefix(EMOJI));
    for (index, emoji) in (0..).zip(EMOJIS) {
        let cell = Component::Button(Button {
            active: picked == Some(emoji),
            ..parts::plain(emoji, None, ButtonStyle::Ghost)
        });
        grid.insert(&create(Hook::Pick(index), &cell)?, None);
    }
    Some(grid)
}

fn redraw() {
    OPEN.with_borrow_mut(|open| {
        let open = open.as_mut()?;
        let icon = icon_of(open.folder);
        let head = draw_head(&open.title, icon.as_deref())?;
        let grid = draw_grid(icon.as_deref())?;
        open.root.insert(&head, Some(&open.head));
        open.root.remove(&open.head);
        open.head = head;
        if let Some(old) = open.grid.take() {
            open.root.remove(&old);
        }
        open.root.insert(&grid, None);
        open.grid = Some(grid);
        for old in open.ends.drain(..) {
            open.footer.remove(&old);
        }
        if icon.is_some() {
            open.ends
                .push(button("Remove Icon", ButtonStyle::Danger, Hook::IconGone)?);
        }
        open.ends
            .push(button("Done", ButtonStyle::Primary, Hook::IconDone)?);
        for end in &open.ends {
            open.footer.insert(end, None);
        }
        Some(())
    });
}

async fn choose(folder: u64, user: Option<u64>) {
    match import_file(PICK.to_owned()).await {
        Ok(true) => {
            let picked = storage::get(PICK).and_then(|text| Json::parse(&text)?.text());
            let Some(address) = picked else {
                return;
            };
            if current_user() == user && is_on(Toggle::CustomFolderIcons) {
                change(folder, Some(address));
                empty_field();
            } else {
                forget_unused(&address);
            }
        }
        Ok(false) => {}
        Err(err) => {
            write(Level::Warn, &format!("folder icons: {}", err.name()));
            toast("Couldn't use that picture. It can have up to 24 MB and 24 megapixels");
        }
    }
}

fn show_emoji(folder: u64, emoji: &str) {
    let address = format!("{EMOJI}{emoji}");
    if set_folder_icon(NO_FOLDER, &address).is_ok() {
        change(folder, Some(address));
    }
}

pub async fn event(tag: Hook, event: UiEvent) {
    let Some((folder, user)) =
        OPEN.with_borrow(|open| open.as_ref().map(|open| (open.folder, open.user)))
    else {
        return;
    };
    match (tag, event) {
        (Hook::IconFile, UiEvent::Press) => choose(folder, user).await,
        (Hook::IconTyped, UiEvent::Input(typed) | UiEvent::Submit(typed)) => {
            let typed = typed.trim();
            if !typed.is_empty() {
                show_emoji(folder, typed);
            }
        }
        (Hook::Pick(index), UiEvent::Press) => {
            let emoji = usize::try_from(index)
                .ok()
                .and_then(|index| EMOJIS.get(index));
            if let Some(emoji) = emoji {
                show_emoji(folder, emoji);
                empty_field();
            }
        }
        (Hook::IconGone, UiEvent::Press) => {
            change(folder, None);
            empty_field();
        }
        (Hook::IconDone, UiEvent::Press) | (Hook::IconWindow, UiEvent::Dismissed) => close(),
        _ => {}
    }
}
