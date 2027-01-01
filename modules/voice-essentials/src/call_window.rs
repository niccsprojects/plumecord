use std::cell::RefCell;
use std::collections::HashMap;

use plumecord_sdk::avatar;

use crate::call_log::{Entry, TITLE, What, after};
use crate::parts::{self, hint};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{
    Align, Component, Dialog, DialogSize, Image, Mounted, Node, Scroll, Space, TextStyle,
    open_dialog, toast,
};
use crate::{Hook, times};

const HEIGHT: u32 = 420;
const FACE: u32 = 24;
const MOST: usize = 200;
const PEOPLE: &str = "SELECT k, coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
    json_extract(CAST(v AS TEXT), '$.username')), json_extract(CAST(v AS TEXT), '$.avatar') \
    FROM users WHERE k IN (SELECT printf('%020d', value) FROM json_each(?))";
const CHANNELS: &str = "SELECT substr(k, 22), json_extract(CAST(v AS TEXT), '$.name') \
    FROM channels WHERE substr(k, 22) IN (SELECT printf('%020d', value) FROM json_each(?)) \
    AND coalesce(json_extract(CAST(v AS TEXT), '$.flags'), 0) & 131072 = 0";

struct Window {
    _dialog: Mounted,
    list: Node,
    empty: Option<Node>,
    rows: Vec<Node>,
    drawn: u64,
}

#[derive(Default)]
struct Names {
    people: HashMap<u64, (Option<String>, Option<String>)>,
    channels: HashMap<u64, String>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

pub fn close() {
    WINDOW.set(None);
}

pub async fn open() {
    close();
    let Some(window) = window() else {
        toast("Couldn't open the call log");
        return;
    };
    WINDOW.set(Some(window));
    refresh().await;
}

fn window() -> Option<Window> {
    let root = Node::create(
        Hook::LogWindow.into(),
        &parts::column(Space::Md, Align::Stretch),
    )
    .ok()?;
    let list = part(&Component::Scroll(Scroll {
        max_height: Some(HEIGHT),
        columns: 1,
    }))?;
    let empty = after(0).is_empty().then(|| {
        let text = parts::text("Nothing happened yet", TextStyle::Muted, None);
        part(&text).map(|node| hint(node, &["text-sm", "center"]))
    });
    let empty = empty.flatten();
    if let Some(empty) = &empty {
        list.insert(empty, None);
    }
    root.insert(&list, None);
    let look = Dialog {
        title: TITLE.to_owned(),
        subtitle: None,
        size: DialogSize::Small,
    };
    Some(Window {
        _dialog: open_dialog(&look, &root, None).ok()?,
        list,
        empty,
        rows: Vec::new(),
        drawn: 0,
    })
}

pub async fn refresh() {
    let Some(drawn) = WINDOW.with_borrow(|window| window.as_ref().map(|window| window.drawn))
    else {
        return;
    };
    let fresh = after(drawn);
    if fresh.is_empty() {
        return;
    }
    let names = names(&fresh).await;
    WINDOW.with_borrow_mut(|window| {
        if let Some(window) = window {
            for entry in &fresh {
                window.add(entry, &names);
            }
        }
    });
}

impl Window {
    fn add(&mut self, entry: &Entry, names: &Names) {
        if entry.number <= self.drawn {
            return;
        }
        self.drawn = entry.number;
        let Some(row) = draw(entry, names) else {
            return;
        };
        if let Some(empty) = self.empty.take() {
            self.list.remove(&empty);
        }
        self.list.insert(&row, self.rows.last());
        self.rows.push(row);
        if self.rows.len() > MOST {
            self.list.remove(&self.rows.remove(0));
        }
    }
}

fn part(component: &Component) -> Option<Node> {
    Node::create(Hook::LogPart.into(), component).ok()
}

fn draw(entry: &Entry, names: &Names) -> Option<Node> {
    let (known_name, known_face) = names.people.get(&entry.user).cloned().unwrap_or_default();
    let row = hint(part(&parts::row(Space::Md, true))?, &["message"]);
    let face = entry.face.clone().or(known_face).filter(|hash| {
        hash.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    });
    if let Some(picture) = part(&Component::Image(Image {
        url: avatar(entry.user, face.as_deref(), 64),
        width: FACE,
        height: FACE,
    })) {
        row.insert(&hint(picture, &["round"]), None);
    }
    let name = if entry.own {
        "You".to_owned()
    } else {
        entry
            .name
            .clone()
            .or(known_name)
            .unwrap_or_else(|| "Someone".to_owned())
    };
    let channel = |id: u64, other: &str| {
        names
            .channels
            .get(&id)
            .cloned()
            .unwrap_or_else(|| other.to_owned())
    };
    let what = match entry.what {
        What::Entered(id) => format!("joined {}", channel(id, "the call")),
        What::Joined => "joined".to_owned(),
        What::Left => "left".to_owned(),
        What::Moved(id) => format!("moved to {}", channel(id, "another channel")),
        What::Streams(true) => "started streaming".to_owned(),
        What::Streams(false) => "stopped streaming".to_owned(),
        What::Camera(true) => "turned the camera on".to_owned(),
        What::Camera(false) => "turned the camera off".to_owned(),
    };
    let time = times::shown_ms(entry.at, times::TimeStyle::Clock);
    for (value, style, name) in [
        (&name, TextStyle::Body, Some("message-name")),
        (&what, TextStyle::Body, None),
        (&time, TextStyle::Label, Some("message-time")),
    ] {
        let node = part(&parts::text(value, style, None))?;
        row.insert(&hint(node, name.as_slice()), None);
    }
    Some(row)
}

fn text(field: Option<&Field>) -> Option<String> {
    match field {
        Some(Field::Text(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

async fn found(query: &str, mut ids: Vec<u64>) -> Vec<Vec<Field>> {
    if ids.is_empty() {
        return Vec::new();
    }
    ids.sort_unstable();
    ids.dedup();
    sql(query.to_owned(), vec![format!("{ids:?}")])
        .await
        .map_or_default(|found| found.rows)
}

async fn names(entries: &[Entry]) -> Names {
    let unknown = entries
        .iter()
        .filter(|entry| entry.name.is_none() || entry.face.is_none())
        .map(|entry| entry.user)
        .collect();
    let channels = entries
        .iter()
        .filter_map(|entry| match entry.what {
            What::Entered(channel) | What::Moved(channel) => Some(channel),
            _ => None,
        })
        .collect();
    let key = |row: &[Field]| text(row.first())?.parse().ok();
    Names {
        people: found(PEOPLE, unknown)
            .await
            .iter()
            .filter_map(|row| Some((key(row)?, (text(row.get(1)), text(row.get(2))))))
            .collect(),
        channels: found(CHANNELS, channels)
            .await
            .iter()
            .filter_map(|row| Some((key(row)?, text(row.get(1))?)))
            .collect(),
    }
}

pub async fn name_of(user: u64) -> Option<String> {
    text(found(PEOPLE, vec![user]).await.first()?.get(1))
}
