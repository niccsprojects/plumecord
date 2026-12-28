use std::cell::RefCell;
use std::collections::HashSet;

use crate::diffs::{self, Painted};
use crate::entries::{Entry, STATE, logged};
use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::markup::{Piece, pictured_part, pieces};
use crate::options::{SEPARATED_DIFFS, SHOW_DIFFS, switch};
use crate::rules::written_at;
use crate::sunbird::plugin::host::{current_user, now};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::ui::{
    Align, Component, Dialog, DialogSize, Image, Mounted, Node, Scroll, Select, SelectEntry, Space,
    TextStyle, open_dialog, toast,
};
use crate::window::{
    author_name, clock, create, day, drawn_text, heading, hinted, pictured_text, stack,
};
use crate::{Hook, names, parts};

const TITLE: &str = "Edits";
const NOT_KEPT: &str = "The first version, not kept";
const WAYS: [(Way, &str, &str); 3] = [
    (Way::Each, "each", "Each change"),
    (Way::Last, "last", "Against the last"),
    (Way::Plain, "plain", "Plain text"),
];
const HEIGHT: u32 = 420;
const EMOJI: u32 = 22;
const MOST_PIECES: usize = 600;

struct Version {
    at: u64,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Each,
    Last,
    Plain,
}

struct Shown {
    _dialog: Mounted,
    page: Node,
    list: Node,
    id: u64,
    versions: Vec<Version>,
    entry: Entry,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static WHOLE: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
}

fn versions(id: u64, entry: &Entry) -> Vec<Version> {
    let mut changes = entry
        .changes
        .iter()
        .filter(|change| !change.removed)
        .peekable();
    let Some(first) = changes.peek() else {
        return Vec::new();
    };
    let mut at = first.since.unwrap_or_else(|| written_at(id));
    let mut versions = changes
        .map(|change| Version {
            at: std::mem::replace(&mut at, change.at),
            text: change.text.clone(),
        })
        .collect::<Vec<_>>();
    versions.push(Version {
        at,
        text: entry.content.clone(),
    });
    versions
}

fn found(id: u64) -> Option<(Entry, Vec<Version>)> {
    let entry = logged(id).then(|| STATE.with_borrow(|state| state.seen.get(&id).cloned()))??;
    let versions = versions(id, &entry);
    (!versions.is_empty()).then_some((entry, versions))
}

pub fn any(id: u64) -> bool {
    found(id).is_some()
}

pub fn compared(id: u64) -> bool {
    switch(SHOW_DIFFS) && !WHOLE.with_borrow(|whole| whole.contains(&id))
}

pub fn compare_or_not(id: u64) {
    WHOLE.with_borrow_mut(|whole| {
        if !whole.remove(&id) {
            whole.insert(id);
        }
    });
}

pub fn diff_row(tag: Hook, id: u64) -> bool {
    switch(SHOW_DIFFS) && compared(id) == (tag == Hook::DiffsOff) && any(id)
}

pub async fn open(id: u64) {
    SHOWN.set(None);
    let Some((entry, versions)) = found(id) else {
        toast("No earlier version of this message was logged");
        return;
    };
    let front = current_user();
    let found = names::find([&entry]).await;
    if current_user() != front || !logged(id) {
        return;
    }
    names::learn(found);
    match build(id, entry, versions) {
        Some(shown) => SHOWN.set(Some(shown)),
        None => toast("Couldn't open the edits"),
    }
}

fn build(id: u64, entry: Entry, versions: Vec<Version>) -> Option<Shown> {
    let root = create(
        Hook::Versions,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    let way = if compared(id) { Way::Each } else { Way::Plain };
    if versions.len() > 1 {
        root.insert(&ways(way)?, None);
    }
    let page = create(
        Hook::Versions,
        &Component::Scroll(Scroll {
            max_height: Some(HEIGHT),
            columns: 1,
        }),
    )?;
    let list = drawn(id, &entry, &versions, way)?;
    page.insert(&list, None);
    root.insert(&page, None);
    let newest = versions.last().map_or(0, |version| version.at);
    let dialog = open_dialog(
        &Dialog {
            title: TITLE.to_owned(),
            subtitle: Some(format!("{}, {}", author_name(&entry), day(newest))),
            size: DialogSize::Small,
        },
        &root,
        None,
    )
    .inspect_err(|err| write(Level::Warn, &format!("opening the edit history: {err:?}")))
    .ok()?;
    Some(Shown {
        _dialog: dialog,
        page,
        list,
        id,
        versions,
        entry,
    })
}

fn ways(chosen: Way) -> Option<Node> {
    let value = |way| WAYS.iter().find(|(known, ..)| *known == way);
    let select = Select {
        entries: WAYS
            .iter()
            .map(|&(_, value, label)| SelectEntry {
                value: value.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
        selected: value(chosen).map(|(_, value, _)| (*value).to_owned()),
    };
    let tag = Hook::ShowDiff.into();
    Node::create_segmented(tag, &select)
        .or_else(|_| Node::create_select(tag, &select))
        .ok()
}

fn drawn(id: u64, entry: &Entry, versions: &[Version], way: Way) -> Option<Node> {
    let list = create(
        Hook::Versions,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    let mut shown_day = day(versions.last()?.at);
    let mut first = true;
    let mut add = |at: u64, said: &Node| {
        if !std::mem::take(&mut first) {
            list.insert(&create(Hook::Versions, &Component::Divider)?, None);
        }
        let of = day(at);
        if of != shown_day {
            list.insert(&heading(&of)?, None);
            shown_day = of;
        }
        let row = create(
            Hook::Versions,
            &Component::Row(parts::stack(Space::Lg, Align::Start)),
        )?;
        row.insert(&hinted(&clock(at), TextStyle::Muted, None, "label")?, None);
        row.insert(said, None);
        list.insert(&row, None);
        Some(())
    };
    for index in (0..versions.len()).rev() {
        add(versions[index].at, &body(entry, versions, index, way)?)?;
    }
    let unlogged = entry
        .changes
        .iter()
        .any(|change| !change.removed && change.since.is_some());
    if unlogged {
        let said = hinted(NOT_KEPT, TextStyle::Muted, None, "text-sm")?;
        add(written_at(id), &said)?;
    }
    Some(list)
}

fn body(entry: &Entry, versions: &[Version], index: usize, way: Way) -> Option<Node> {
    let shown = versions.get(index)?;
    let apart = switch(SEPARATED_DIFFS);
    let parts = match way {
        Way::Each => index
            .checked_sub(1)
            .and_then(|before| versions.get(before))
            .and_then(|before| diffs::painted(&before.text, &shown.text, apart)),
        Way::Last => versions[index + 1..]
            .last()
            .and_then(|latest| diffs::painted(&shown.text, &latest.text, apart)),
        Way::Plain => None,
    };
    parts
        .and_then(|parts| painted(entry, &parts))
        .or_else(|| version(entry, &shown.text))
}

fn painted(entry: &Entry, parts: &Painted) -> Option<Node> {
    let texts = names::within(entry, |names| {
        parts
            .iter()
            .map(|(text, color)| (pictured_part(text, names, now()), *color))
            .collect::<Vec<_>>()
    });
    let mut lines = vec![Vec::new()];
    for (text, color) in &texts {
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if let Some(last) = lines.last_mut() {
                last.extend(pieces(line).into_iter().map(|piece| (piece, *color)));
            }
        }
    }
    if lines.iter().flatten().count() > MOST_PIECES {
        return None;
    }
    let column = create(
        Hook::Versions,
        &Component::Column(stack(Space::None, Align::Start)),
    )?;
    for line in lines {
        let row = create(
            Hook::Versions,
            &Component::Row(stack(Space::None, Align::Center)),
        )?;
        for (piece, color) in line {
            row.insert(&drawn_piece(piece, color)?, None);
        }
        column.insert(&row, None);
    }
    Some(column)
}

fn drawn_piece(piece: Piece<'_>, color: Option<u32>) -> Option<Node> {
    match piece {
        Piece::Text(text) => hinted(text, TextStyle::Body, color, "message-body"),
        Piece::Emoji { id, animated } => {
            let kind = if animated { "gif" } else { "png" };
            let image = Image {
                url: format!("https://cdn.discordapp.com/emojis/{id}.{kind}?size=44"),
                width: EMOJI,
                height: EMOJI,
            };
            create(Hook::Versions, &Component::Image(image))
        }
    }
}

fn version(entry: &Entry, text: &str) -> Option<Node> {
    let text = pictured_text(entry, text);
    let text = if text.trim().is_empty() {
        "(empty)"
    } else {
        &text
    };
    drawn_text(text, TextStyle::Body)
}

pub fn event(tag: Hook, event: &UiEvent) {
    match (tag, event) {
        (Hook::Versions, UiEvent::Dismissed) => SHOWN.set(None),
        (Hook::ShowDiff, UiEvent::Input(value)) => {
            let Some(&(way, ..)) = WAYS.iter().find(|(_, known, _)| known == value) else {
                return;
            };
            SHOWN.with_borrow_mut(|shown| {
                if let Some(shown) = shown {
                    shown.draw(way);
                }
            });
        }
        _ => {}
    }
}

impl Shown {
    fn draw(&mut self, way: Way) {
        let Some(list) = drawn(self.id, &self.entry, &self.versions, way) else {
            return;
        };
        self.page.remove(&self.list);
        self.page.insert(&list, None);
        self.list = list;
    }
}
