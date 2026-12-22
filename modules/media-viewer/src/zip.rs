use std::cell::{Cell, RefCell};

use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::files::{
    Listing, Row, ZIP_CAP, ZipError, bytes_text, is_discords, is_zip, rows, summary, title,
    zip_entries,
};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::http::{FetchError, Method, Request, fetch};
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Choice, Component, Dialog, DialogSize, MessageAction, Mounted,
    Node, Scroll, Space, Stack, Text, TextStyle, mount, open_dialog, toast,
};
use crate::{Hook, once};

const LABEL: &str = "Preview";
const LIMIT_HEADER: &str = "plumecord-limit";
const LIST_HEIGHT: u32 = 420;
const PAGE: usize = 100;
const TOO_LARGE: &str = "This zip is larger than 25 MB";
const NOT_DOWNLOADED: &str = "This zip could not be downloaded";

struct Preview {
    _dialog: Mounted,
    root: Node,
    list: Option<Node>,
    more: Option<Node>,
    rows: Vec<Row>,
    drawn: usize,
}

struct Zip {
    name: String,
    url: String,
}

thread_local! {
    static OPEN: RefCell<Option<Preview>> = const { RefCell::new(None) };
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

pub fn row() -> MessageAction {
    MessageAction {
        row: Choice {
            label: LABEL.to_owned(),
            icon: Some(Icon::Mana("Eye".to_owned())),
            danger: false,
        },
        priority: 0,
        conditional: true,
        children: Vec::new(),
    }
}

fn zip_of(message: &Message) -> Option<Zip> {
    let sizes = message
        .json()
        .get("attachments")
        .map_or_default(|files| files.items());
    message
        .attachments()
        .iter()
        .enumerate()
        .find_map(|(at, file)| {
            let name = file.filename()?;
            let url = file.url().filter(|url| is_discords(url))?;
            let size = sizes
                .get(at)
                .and_then(|file| file.get("size"))
                .and_then(|size| size.unsigned())
                .unwrap_or(0);
            (is_zip(&name, file.content_type().as_deref()) && size <= ZIP_CAP as u64)
                .then_some(Zip { name, url })
        })
}

pub fn shows_on(message: &Message) -> bool {
    zip_of(message).is_some()
}

async fn download(url: String) -> Result<Vec<u8>, &'static str> {
    let response = fetch(Request {
        method: Method::Get,
        url,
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

pub async fn preview(message: &Message) {
    let Some(zip) = zip_of(message) else {
        return;
    };
    if LOADING.get() {
        toast("Another zip is still loading");
        return;
    }
    OPEN.set(None);
    if open(&zip.name).is_none() {
        once(Level::Warn, "zip preview: the dialog could not be opened");
        toast("The preview could not be opened");
        return;
    }
    LOADING.set(true);
    let listed = match download(zip.url).await {
        Ok(bytes) => zip_entries(&bytes).map_err(ZipError::text),
        Err(refused) => Err(refused),
    };
    LOADING.set(false);
    match &listed {
        Ok(_) => once(Level::Info, "zip preview: listed a zip"),
        Err(refused) => once(Level::Info, &format!("zip preview: refused, {refused}")),
    }
    OPEN.with_borrow_mut(|open| {
        if let Some(open) = open {
            open.fill(listed);
        }
    });
}

pub fn close() {
    OPEN.set(None);
}

pub fn event(tag: Hook, event: &Event) {
    match (tag, event) {
        (Hook::ZipDialog, Event::Dismissed) => close(),
        (Hook::ZipMore, Event::Press) => OPEN.with_borrow_mut(|open| {
            if let Some(open) = open {
                open.draw_more();
            }
        }),
        _ => {}
    }
}

fn open(name: &str) -> Option<()> {
    let root = create(Hook::ZipDialog, &column(Space::Md))?;
    let loading = small("Loading…")?;
    root.insert(&loading, None);
    let dialog = open_dialog(
        &Dialog {
            title: title(name),
            subtitle: None,
            size: DialogSize::Medium,
        },
        &root,
        None,
    )
    .ok()?;
    OPEN.set(Some(Preview {
        _dialog: dialog,
        root,
        list: Some(loading),
        more: None,
        rows: Vec::new(),
        drawn: 0,
    }));
    Some(())
}

impl Preview {
    fn fill(&mut self, listed: Result<Listing, &'static str>) {
        if let Some(loading) = self.list.take() {
            self.root.remove(&loading);
        }
        let line = listed
            .as_ref()
            .map_or_else(|refused| (*refused).to_owned(), summary);
        if let Some(line) = small(&line) {
            self.root.insert(&line, None);
        }
        self.rows = listed.map_or_else(|_| Vec::new(), |listing| rows(&listing.entries));
        if self.rows.is_empty() {
            return;
        }
        let scroll = create(
            Hook::ZipPart,
            &Component::Scroll(Scroll {
                max_height: Some(LIST_HEIGHT),
                columns: 1,
            }),
        );
        let (Some(scroll), Some(list)) = (scroll, create(Hook::ZipPart, &column(Space::Xs))) else {
            return;
        };
        scroll.insert(&list, None);
        self.root.insert(&scroll, None);
        self.list = Some(list);
        self.draw_more();
    }

    fn draw_more(&mut self) {
        let Some(list) = &self.list else {
            return;
        };
        let end = self.rows.len().min(self.drawn + PAGE);
        for row in &self.rows[self.drawn..end] {
            if let Some(node) = line(row) {
                list.insert(&node, None);
            }
        }
        self.drawn = end;
        if end == self.rows.len() {
            if let Some(more) = self.more.take() {
                self.root.remove(&more);
            }
        } else if self.more.is_none() {
            self.more = more_button();
            if let Some(more) = &self.more {
                self.root.insert(more, None);
            }
        }
    }
}

fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component).ok()
}

const fn column(gap: Space) -> Component {
    Component::Column(Stack {
        gap,
        align: Align::Stretch,
        wrap: false,
    })
}

fn flat(gap: Space) -> Option<Node> {
    create(
        Hook::ZipPart,
        &Component::Row(Stack {
            gap,
            align: Align::Center,
            wrap: false,
        }),
    )
}

fn text(value: &str, style: TextStyle, hint: &str) -> Option<Node> {
    let node = create(
        Hook::ZipPart,
        &Component::Text(Text {
            value: value.to_owned(),
            style,
            color: None,
        }),
    )?;
    let _ = mount(&format!("hint:{hint}"), &node);
    Some(node)
}

fn small(value: &str) -> Option<Node> {
    text(value, TextStyle::Muted, "text-sm")
}

fn more_button() -> Option<Node> {
    let holder = flat(Space::None)?;
    let button = create(
        Hook::ZipMore,
        &Component::Button(Button {
            label: format!("Show {PAGE} more"),
            icon: None,
            style: ButtonStyle::Secondary,
            active: false,
            disabled: false,
        }),
    )?;
    holder.insert(&button, None);
    Some(holder)
}

fn line(row: &Row) -> Option<Node> {
    let node = flat(Space::Sm)?;
    if row.depth > 0 {
        let indent = flat(Space::Lg)?;
        for _ in 0..=row.depth {
            indent.insert(&text("", TextStyle::Label, "text-sm")?, None);
        }
        node.insert(&indent, None);
    }
    let icon = if row.size.is_some() { "File" } else { "Folder" };
    let icon = create(Hook::ZipPart, &Component::Icon(Icon::Mana(icon.to_owned())));
    if let Some(icon) = icon {
        node.insert(&icon, None);
    }
    node.insert(&text(&row.name, TextStyle::Body, "text-sm")?, None);
    if let Some(size) = row.size {
        node.insert(
            &text(&bytes_text(size), TextStyle::Label, "message-time")?,
            None,
        );
    }
    Some(node)
}
