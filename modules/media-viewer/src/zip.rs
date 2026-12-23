use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::files::{
    ENTRIES, Folder, Listing, Name, Opens, ZIP_CAP, ZipError, file_name, folders, is_discords,
    is_zip, opening, opens, size_text, title, unpacked, zip_entries,
};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::http::{FetchError, Method, Request, fetch};
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Choice, Component, Dialog, DialogSize, Image, MessageAction,
    Mounted, Node, Scroll, Space, Stack, Text, TextStyle, copy, mount, open_dialog, toast,
};
use crate::{Hook, once};

const LABEL: &str = "Preview ZIP";
const LIMIT_HEADER: &str = "plumecord-limit";
const TEXT_HEIGHT: u32 = 480;
const PAGE: usize = 100;
const TOO_LARGE: &str = "This zip is larger than 50 MB";
const NOT_DOWNLOADED: &str = "This zip could not be downloaded";
const LOADING: &str = "Loading ZIP preview...";
const NOT_OPENED: &str = "This file could not be opened";
const OWN_PICTURE: &str = "plumecord:picture";
const OWN_SAVE: &str = "plumecord:save/";
const KEPT: u16 = 201;
const ASKING: u16 = 202;

struct Zip {
    url: String,
    bytes: Vec<u8>,
    listing: Listing,
    root: Folder,
}

struct Panel {
    _card: Mounted,
    root: Node,
    drawn: Option<Node>,
    zip: Option<Arc<Zip>>,
    path: Vec<Name>,
    rows: usize,
}

enum Link {
    Folder(Vec<Name>),
    File(usize),
    More,
}

struct Opened {
    _dialog: Mounted,
    name: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Links {
    next: u32,
    of: BTreeMap<u32, (u64, Link)>,
}

struct Attached {
    id: u64,
    url: String,
}

thread_local! {
    static PANELS: RefCell<BTreeMap<u64, Panel>> = const { RefCell::new(BTreeMap::new()) };
    static LINKS: RefCell<Links> = RefCell::new(Links::default());
    static LAST: RefCell<Option<Arc<Zip>>> = const { RefCell::new(None) };
    static OPENED: RefCell<Option<Opened>> = const { RefCell::new(None) };
}

pub fn row() -> MessageAction {
    MessageAction {
        row: Choice {
            label: LABEL.to_owned(),
            icon: Some(Icon::Mana("ChevronSmallDown".to_owned())),
            danger: false,
        },
        priority: 0,
        conditional: true,
        children: Vec::new(),
    }
}

fn attached(message: &Message) -> Option<Attached> {
    let sizes = message
        .json()
        .get("attachments")
        .map_or_default(|files| files.items());
    message
        .attachments()
        .iter()
        .enumerate()
        .find_map(|(at, file)| {
            let url = file.url().filter(|url| is_discords(url))?;
            let size = sizes
                .get(at)
                .and_then(|file| file.get("size"))
                .and_then(|size| size.unsigned())
                .unwrap_or(0);
            (is_zip(&file.filename()?, file.content_type().as_deref()) && size <= ZIP_CAP as u64)
                .then_some(Attached {
                    id: file.id()?,
                    url,
                })
        })
}

pub fn shows_on(message: &Message) -> bool {
    attached(message).is_some()
}

async fn download(url: &str) -> Result<Vec<u8>, &'static str> {
    let response = fetch(Request {
        method: Method::Get,
        url: url.to_owned(),
        headers: vec![(LIMIT_HEADER.to_owned(), (ZIP_CAP + 1).to_string())],
        body: None,
    })
    .await
    .map_err(|err| match err {
        FetchError::TooLarge => TOO_LARGE,
        _ => NOT_DOWNLOADED,
    })?;
    if response.status != 200 {
        return Err(NOT_DOWNLOADED);
    }
    if response.body.len() > ZIP_CAP {
        return Err(TOO_LARGE);
    }
    Ok(response.body)
}

async fn load(url: String) -> Result<Arc<Zip>, &'static str> {
    let last = LAST.with_borrow(|last| last.clone().filter(|last| last.url == url));
    if let Some(last) = last {
        return Ok(last);
    }
    let bytes = download(&url).await?;
    let listing = zip_entries(&bytes).map_err(ZipError::text)?;
    let zip = Arc::new(Zip {
        url,
        root: folders(&listing.entries),
        bytes,
        listing,
    });
    LAST.set(Some(Arc::clone(&zip)));
    Ok(zip)
}

pub async fn toggle(message: &Message) {
    let Some(Attached { id, url }) = attached(message) else {
        return;
    };
    if PANELS
        .with_borrow_mut(|panels| panels.remove(&id))
        .is_some()
    {
        forget(id);
        return;
    }
    if unfold(id).is_none() {
        once(Level::Warn, "zip preview: the card could not be unfolded");
        toast("The preview could not be opened");
        return;
    }
    let loaded = load(url).await;
    match &loaded {
        Ok(_) => once(Level::Info, "zip preview: listed a zip"),
        Err(refused) => once(Level::Info, &format!("zip preview: refused, {refused}")),
    }
    PANELS.with_borrow_mut(|panels| {
        let Some(panel) = panels.get_mut(&id) else {
            return;
        };
        match loaded {
            Ok(zip) => {
                panel.zip = Some(zip);
                panel.draw(id);
            }
            Err(refused) => panel.show(text(refused, TextStyle::Muted)),
        }
    });
}

fn unfold(id: u64) -> Option<()> {
    let root = column()?;
    let loading = text(LOADING, TextStyle::Muted)?;
    root.insert(&loading, None);
    let card = mount(&format!("attachment-{id}"), &root).ok()?;
    PANELS.with_borrow_mut(|panels| {
        panels.insert(
            id,
            Panel {
                _card: card,
                root,
                drawn: Some(loading),
                zip: None,
                path: Vec::new(),
                rows: PAGE,
            },
        )
    });
    Some(())
}

fn forget(id: u64) {
    LINKS.with_borrow_mut(|links| links.of.retain(|_, (of, _)| *of != id));
}

pub fn close() {
    PANELS.take();
    LINKS.take();
    LAST.take();
    OPENED.take();
}

pub async fn event(tag: Hook, event: &Event) {
    match (tag, event) {
        (Hook::ZipDialog, Event::Dismissed) => drop(OPENED.take()),
        (Hook::ZipCopy, Event::Press) => OPENED.with_borrow(|opened| {
            if let Some(opened) = opened {
                copy(&String::from_utf8_lossy(&opened.bytes));
                toast("File contents copied to clipboard!");
            }
        }),
        (Hook::ZipSave, Event::Press) => save().await,
        (Hook::ZipLink(link), Event::Press) => {
            let followed = LINKS.with_borrow_mut(|links| links.of.remove(&link));
            if let Some((id, link)) = followed {
                follow(id, link).await;
            }
        }
        _ => {}
    }
}

async fn follow(id: u64, link: Link) {
    let file = PANELS.with_borrow_mut(|panels| {
        let panel = panels.get_mut(&id)?;
        match link {
            Link::File(at) => {
                let zip = panel.zip.clone();
                panel.draw(id);
                return zip.map(|zip| (zip, at));
            }
            Link::Folder(path) => {
                panel.path = path;
                panel.rows = PAGE;
            }
            Link::More => panel.rows += PAGE,
        }
        panel.draw(id);
        None
    });
    if let Some((zip, at)) = file
        && open(&zip, at).await.is_none()
    {
        toast(NOT_OPENED);
    }
}

async fn post(url: String, body: Vec<u8>, status: u16) -> Option<Vec<u8>> {
    let answer = fetch(Request {
        method: Method::Post,
        url,
        headers: Vec::new(),
        body: Some(body),
    })
    .await
    .ok()?;
    (answer.status == status).then_some(answer.body)
}

async fn save() {
    let file = OPENED.with_borrow(|opened| {
        let opened = opened.as_ref()?;
        Some((format!("{OWN_SAVE}{}", opened.name), opened.bytes.clone()))
    });
    if let Some((url, bytes)) = file
        && post(url, bytes, ASKING).await.is_none()
    {
        toast("This file could not be saved");
    }
}

async fn open(zip: &Zip, at: usize) -> Option<()> {
    let entry = zip.listing.entries.get(at)?;
    let how = opens(entry)?;
    let bytes = unpacked(&zip.bytes, &zip.listing, entry)?;
    let picture = if how == Opens::Picture {
        let address = post(OWN_PICTURE.to_owned(), bytes.clone(), KEPT).await?;
        Some(String::from_utf8(address).ok()?)
    } else {
        None
    };
    let root = create(Hook::ZipDialog, &stacked(Space::Sm))?;
    match picture {
        Some(url) => {
            let image = Component::Image(Image {
                url,
                width: 0,
                height: 0,
            });
            root.insert(&create(Hook::ZipPart, &image)?, None);
        }
        None => insert_text(&root, &String::from_utf8_lossy(&bytes))?,
    }
    let footer = create(Hook::ZipPart, &stacked(Space::Sm))?;
    if how == Opens::Text {
        footer.insert(
            &button(Hook::ZipCopy, "Copy", ButtonStyle::Secondary)?,
            None,
        );
    }
    footer.insert(
        &button(Hook::ZipSave, "Download", ButtonStyle::Primary)?,
        None,
    );
    let name = file_name(&entry.name).to_owned();
    OPENED.take();
    let dialog = open_dialog(
        &Dialog {
            title: title(&name),
            subtitle: None,
            size: DialogSize::Large,
        },
        &root,
        Some(&footer),
    )
    .ok()?;
    OPENED.set(Some(Opened {
        _dialog: dialog,
        name,
        bytes,
    }));
    Some(())
}

fn insert_text(root: &Node, text: &str) -> Option<()> {
    let (shown, whole) = opening(text);
    let scroll = create(
        Hook::ZipPart,
        &Component::Scroll(Scroll {
            max_height: Some(TEXT_HEIGHT),
            columns: 1,
        }),
    )?;
    let code = self::text(shown, TextStyle::Code)?;
    let _ = code.set_code_highlight(true);
    scroll.insert(&code, None);
    root.insert(&scroll, None);
    if !whole {
        let note = "Only the beginning is shown, Copy and Download take all of it";
        root.insert(&self::text(note, TextStyle::Muted)?, None);
    }
    Some(())
}

fn button(tag: Hook, label: &str, style: ButtonStyle) -> Option<Node> {
    create(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon: None,
            style,
            active: false,
            disabled: false,
        }),
    )
}

impl Panel {
    fn show(&mut self, content: Option<Node>) {
        if let Some(drawn) = self.drawn.take() {
            self.root.remove(&drawn);
        }
        if let Some(content) = &content {
            self.root.insert(content, None);
        }
        self.drawn = content;
    }

    fn draw(&mut self, id: u64) {
        forget(id);
        let content = self
            .zip
            .as_ref()
            .and_then(|zip| listed(id, zip, &self.path, self.rows));
        self.show(content);
    }
}

fn listed(id: u64, zip: &Zip, path: &[Name], rows: usize) -> Option<Node> {
    if zip.listing.entries.is_empty() {
        return text("This ZIP is empty.", TextStyle::Muted);
    }
    let list = column()?;
    list.insert(&breadcrumb(id, path)?, None);
    if zip.listing.more {
        let line = format!("Only showing first {ENTRIES} entries.");
        list.insert(&text(&line, TextStyle::Muted)?, None);
    }
    let folder = zip.root.at(path)?;
    if folder.folders.is_empty() && folder.files.is_empty() {
        list.insert(&text("This folder is empty.", TextStyle::Muted)?, None);
    }
    for name in folder.folders.keys().take(rows) {
        let inside = path.iter().chain([name]).cloned().collect();
        let row = link(id, &format!("{}/", name.1), Link::Folder(inside))?;
        list.insert(&row, None);
    }
    let left = rows.saturating_sub(folder.folders.len());
    for (name, at) in folder.files.iter().take(left) {
        let entry = zip.listing.entries.get(*at)?;
        let row = flat()?;
        let name = if opens(entry).is_some() {
            link(id, &name.1, Link::File(*at))?
        } else {
            text(&name.1, TextStyle::Muted)?
        };
        row.insert(&name, None);
        row.insert(&text(&size_text(entry.size), TextStyle::Muted)?, None);
        list.insert(&row, None);
    }
    if folder.folders.len() + folder.files.len() > rows {
        list.insert(&link(id, &format!("Show {PAGE} more"), Link::More)?, None);
    }
    Some(list)
}

fn breadcrumb(id: u64, path: &[Name]) -> Option<Node> {
    let line = flat()?;
    let icon = Component::Icon(Icon::Mana("Folder".to_owned()));
    if let Some(icon) = create(Hook::ZipPart, &icon) {
        line.insert(&icon, None);
    }
    let Some((last, above)) = path.split_last() else {
        line.insert(&text("/", TextStyle::Muted)?, None);
        return Some(line);
    };
    line.insert(&link(id, "/", Link::Folder(Vec::new()))?, None);
    for (at, part) in above.iter().enumerate() {
        let to = Link::Folder(path[..=at].to_vec());
        line.insert(&link(id, &part.1, to)?, None);
    }
    line.insert(&text(&format!("{}/", last.1), TextStyle::Muted)?, None);
    Some(line)
}

fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component).ok()
}

const fn stacked(gap: Space) -> Component {
    Component::Column(Stack {
        gap,
        align: Align::Stretch,
        wrap: false,
    })
}

fn column() -> Option<Node> {
    create(
        Hook::ZipPart,
        &Component::Column(Stack {
            gap: Space::None,
            align: Align::Start,
            wrap: false,
        }),
    )
}

fn flat() -> Option<Node> {
    create(
        Hook::ZipPart,
        &Component::Row(Stack {
            gap: Space::Xs,
            align: Align::Center,
            wrap: true,
        }),
    )
}

fn text(value: &str, style: TextStyle) -> Option<Node> {
    create(
        Hook::ZipPart,
        &Component::Text(Text {
            value: value.to_owned(),
            style,
            color: None,
        }),
    )
}

fn link(id: u64, label: &str, to: Link) -> Option<Node> {
    let link = LINKS.with_borrow_mut(|links| {
        let link = links.next;
        links.next = link.wrapping_add(1) % Hook::LINKS;
        links.of.insert(link, (id, to));
        link
    });
    button(Hook::ZipLink(link), label, ButtonStyle::Ghost)
}
