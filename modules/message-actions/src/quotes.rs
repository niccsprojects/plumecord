use std::cell::{Cell as Count, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use plumecord_sdk::{avatar, quoted, unmarked};

use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::host::sleep;
use crate::sunbird::plugin::http::{Method, Request, fetch};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::ui::{
    Align, ButtonStyle, Component, Dialog, DialogSize, Image, Mounted, Node, Space, Toggle,
    UiError, open_dialog, toast,
};
use crate::{FromJson as _, Hook, ToJson as _, fields, parts};

const GRAY: &str = "quoteGrayscale";
const DRAW: &str = "plumecord:quote";
const COPY: &str = "plumecord:quote/copy";
const PASTE: &str = "plumecord:quote/paste";
const PRIVATE_NAMES: &str = "plumecord:private-names";
const LIMIT_HEADER: &str = "plumecord-limit";
const LARGEST_AVATAR: usize = 4 << 20;
const AVATAR_SIZE: u32 = 512;
const SHOWN_WIDE: u32 = 630;
const DONE: u16 = 200;
const MADE: u16 = 201;
const DIALOG_GOES_MS: u32 = 250;
const NOT_DRAWN: &str = "Windows couldn't make the picture";
const NOT_COPIED: &str = "The clipboard is in use, try again";
const BY_HAND: &str = "Copied. Press Ctrl+V in the message box";
const NAMES: &str = "SELECT u.k, json_extract(CAST(u.v AS TEXT), '$.username') FROM users u \
    WHERE u.k IN (SELECT printf('%020d', value) FROM json_each(?1)) UNION ALL \
    SELECT substr(c.k, 22), json_extract(CAST(c.v AS TEXT), '$.name') FROM channels c \
    WHERE substr(c.k, 22) IN (SELECT printf('%020d', value) FROM json_each(?1))";

#[derive(sunbird_sdk::FromJson)]
struct Given {
    names: Vec<String>,
    real: Option<String>,
}

struct Quote {
    text: String,
    name: String,
    handle: String,
    face: Vec<u8>,
}

struct Opened {
    _dialog: Mounted,
    root: Node,
    image: Node,
    quote: Arc<Quote>,
    path: String,
}

thread_local! {
    static OPENED: RefCell<Option<Opened>> = const { RefCell::new(None) };
    static ASKED: Count<u32> = const { Count::new(0) };
}

pub fn settings() -> Vec<Spec> {
    vec![fields::switch(
        GRAY,
        "Start in black and white",
        "For Quote picture. You can switch it in the window",
        true,
    )]
}

pub fn shown(message: &Message) -> bool {
    message
        .content()
        .is_some_and(|text| !text.trim().is_empty())
}

fn marks(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.match_indices('<').filter_map(|(at, _)| {
        let mark = &text[at + 1..];
        Some((at, &mark[..mark.find('>')?]))
    })
}

fn id_in(mark: &str) -> Option<u64> {
    let digits = mark
        .strip_prefix("@!")
        .or_else(|| mark.strip_prefix('@'))
        .or_else(|| mark.strip_prefix('#'))?;
    digits.parse().ok()
}

fn plain(text: &str, names: &HashMap<u64, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, mark) in marks(text) {
        if at < from {
            continue;
        }
        let emoji = || {
            let rest = mark.strip_prefix("a:").or_else(|| mark.strip_prefix(':'))?;
            let (name, id) = rest.split_once(':')?;
            id.parse::<u64>().ok()?;
            Some(format!(":{name}:"))
        };
        let person = || {
            let name = names.get(&id_in(mark)?)?;
            Some(format!("{}{name}", &mark[..1]))
        };
        if let Some(shown) = person().or_else(emoji) {
            out.push_str(&text[from..at]);
            out.push_str(&shown);
            from = at + mark.len() + 2;
        }
    }
    out.push_str(&text[from..]);
    out
}

async fn names_in(text: &str) -> HashMap<u64, String> {
    let ids = marks(text)
        .filter_map(|(_, mark)| id_in(mark))
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return HashMap::new();
    }
    let rows = sql(NAMES.to_owned(), vec![ids.to_json()]).await;
    rows.map_or_default(|rows| {
        rows.rows
            .into_iter()
            .filter_map(|row| match row.as_slice() {
                [Cell::Text(id), Cell::Text(name)] => Some((id.parse().ok()?, name.clone())),
                _ => None,
            })
            .collect()
    })
}

async fn loaded(url: String) -> Vec<u8> {
    let answer = fetch(Request {
        method: Method::Get,
        url,
        headers: vec![(LIMIT_HEADER.to_owned(), LARGEST_AVATAR.to_string())],
        body: None,
    })
    .await;
    answer
        .ok()
        .filter(|answer| answer.status == DONE)
        .map_or_default(|answer| answer.body)
}

async fn post(url: &str, body: Vec<u8>, status: u16) -> Option<Vec<u8>> {
    let answer = fetch(Request {
        method: Method::Post,
        url: url.to_owned(),
        headers: Vec::new(),
        body: Some(body),
    })
    .await
    .ok()?;
    (answer.status == status).then_some(answer.body)
}

async fn drawn(quote: &Quote, gray: bool) -> Option<String> {
    let mut body = format!(
        "{{\"text\":{},\"name\":{},\"handle\":{},\"gray\":{gray}}}\n",
        quoted(&quote.text),
        quoted(&quote.name),
        quoted(&quote.handle),
    )
    .into_bytes();
    body.extend_from_slice(&quote.face);
    String::from_utf8(post(DRAW, body, MADE).await?).ok()
}

fn own_name(user: u64, shown: String) -> Option<String> {
    let Some(text) = storage::get(PRIVATE_NAMES) else {
        return Some(shown);
    };
    let mut given = <BTreeMap<String, Given>>::parse(&text)?;
    match given.remove(&user.to_string()) {
        Some(given) if given.names.contains(&shown) => given.real,
        _ => Some(shown),
    }
}

async fn quote_of(message: &Message) -> Option<Quote> {
    let author = message.json().get("author")?;
    let text = |json: &Json, key: &str| json.get(key)?.text().filter(|text| !text.is_empty());
    let id = author.get("id")?.unsigned()?;
    let handle = text(&author, "username")?;
    let content = message.content()?;
    let names = names_in(&content).await;
    Some(Quote {
        text: plain(unmarked(&content).trim(), &names),
        name: text(&author, "global_name")
            .and_then(|shown| own_name(id, shown))
            .unwrap_or_else(|| handle.clone()),
        handle,
        face: loaded(avatar(id, text(&author, "avatar").as_deref(), AVATAR_SIZE)).await,
    })
}

fn picture(path: &str) -> Component {
    Component::Image(Image {
        url: path.to_owned(),
        width: SHOWN_WIDE,
        height: SHOWN_WIDE / 2,
    })
}

fn window(quote: Arc<Quote>, path: String, gray: bool) -> Result<Opened, UiError> {
    let part = |component: &Component| Node::create(Hook::QuotePart.into(), component);
    let root = Node::create(
        Hook::QuoteDialog.into(),
        &parts::column(Space::Md, Align::Stretch),
    )?;
    let image = part(&picture(&path))?;
    root.insert(&image, None);
    let gray = Component::Toggle(Toggle {
        label: "Grayscale".to_owned(),
        on: gray,
    });
    root.insert(&Node::create(Hook::QuoteGray.into(), &gray)?, None);
    let footer = part(&parts::row(Space::Sm, false))?;
    for (hook, label, style) in [
        (Hook::QuoteCopy, "Copy", ButtonStyle::Secondary),
        (Hook::QuotePaste, "Put in Message Box", ButtonStyle::Primary),
    ] {
        let button = Node::create(hook.into(), &parts::button(label, style))?;
        footer.insert(&button, None);
    }
    let dialog = Dialog {
        title: "Quote Picture".to_owned(),
        subtitle: None,
        size: DialogSize::Medium,
    };
    Ok(Opened {
        _dialog: open_dialog(&dialog, &root, Some(&footer))?,
        root,
        image,
        quote,
        path,
    })
}

fn asks() -> u32 {
    let ask = ASKED.get().wrapping_add(1);
    ASKED.set(ask);
    ask
}

pub fn close() {
    asks();
    OPENED.take();
}

pub async fn open(message: &Message) {
    close();
    let ask = ASKED.get();
    let gray = fields::is_on(GRAY);
    let Some(quote) = quote_of(message).await else {
        toast("There is no text to quote");
        return;
    };
    let path = drawn(&quote, gray).await;
    if ASKED.get() != ask {
        return;
    }
    let Some(path) = path else {
        toast(NOT_DRAWN);
        return;
    };
    match window(Arc::new(quote), path, gray) {
        Ok(opened) => OPENED.set(Some(opened)),
        Err(err) => {
            write(
                Level::Warn,
                &format!("quote picture: the window did not open ({})", err.name()),
            );
            toast("Couldn't open the window");
        }
    }
}

async fn redraw(gray: bool) {
    let Some(quote) = OPENED.with_borrow(|opened| Some(Arc::clone(&opened.as_ref()?.quote))) else {
        return;
    };
    let ask = asks();
    let path = drawn(&quote, gray).await;
    if ASKED.get() != ask {
        return;
    }
    let Some(path) = path else {
        toast(NOT_DRAWN);
        return;
    };
    OPENED.with_borrow_mut(|opened| {
        let Some(opened) = opened else {
            return;
        };
        let Ok(image) = Node::create(Hook::QuotePart.into(), &picture(&path)) else {
            return;
        };
        opened.root.insert(&image, Some(&opened.image));
        opened.root.remove(&opened.image);
        opened.image = image;
        opened.path = path;
    });
}

async fn copy() {
    let Some(path) = OPENED.with_borrow(|opened| Some(opened.as_ref()?.path.clone())) else {
        return;
    };
    let done = post(COPY, path.into_bytes(), DONE).await;
    toast(if done.is_some() { "Copied" } else { NOT_COPIED });
}

async fn paste() {
    let Some(path) = OPENED.take().map(|opened| opened.path) else {
        return;
    };
    let path = path.into_bytes();
    asks();
    if post(COPY, path.clone(), DONE).await.is_none() {
        toast(NOT_COPIED);
        return;
    }
    sleep(DIALOG_GOES_MS).await;
    if post(PASTE, path, DONE).await.is_none() {
        toast(BY_HAND);
    }
}

pub async fn event(tag: Hook, event: Event) {
    match (tag, event) {
        (Hook::QuoteDialog, Event::Dismissed) => close(),
        (Hook::QuoteGray, Event::Toggled(gray)) => redraw(gray).await,
        (Hook::QuoteCopy, Event::Press) => copy().await,
        (Hook::QuotePaste, Event::Press) => paste().await,
        _ => {}
    }
}
