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
    Align, Button, ButtonStyle, Checkbox, Component, Dialog, DialogSize, Image, Mounted, Node,
    Scroll, Space, TextStyle, Toggle, open_dialog, toast,
};
use crate::window::{create, drawn_text, hinted, pictured_text, places, stack, when};
use crate::{Hook, names, parts};

const TITLE: &str = "Message Edit History";
const SHOW_DIFF: &str = "Show Diff";
const NOT_LOGGED: &str = "The first version was not logged";
const HEIGHT: u32 = 420;
const EMOJI: u32 = 22;
const MOST_PIECES: usize = 600;

struct Version {
    at: u64,
    text: String,
}

struct Shown {
    _dialog: Mounted,
    page: Node,
    text: Node,
    tabs: Vec<Node>,
    versions: Vec<Version>,
    entry: Entry,
    current: usize,
    diff: bool,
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
    if let Some(channel) = entry.channel {
        places(&[channel]).await;
    }
    let found = names::find([&entry]).await;
    if current_user() != front || !logged(id) {
        return;
    }
    names::learn(found);
    match build(id, entry, versions) {
        Some(shown) => SHOWN.set(Some(shown)),
        None => toast("The edit history could not be opened"),
    }
}

fn build(id: u64, entry: Entry, versions: Vec<Version>) -> Option<Shown> {
    let current = versions.len() - 1;
    let root = create(
        Hook::Versions,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    let diff = compared(id);
    root.insert(&diff_switch(diff)?, None);
    let bar = create(
        Hook::Versions,
        &Component::Row(stack(Space::Sm, Align::Center)),
    )?;
    let unlogged = entry
        .changes
        .iter()
        .any(|change| !change.removed && change.since.is_some());
    if unlogged {
        bar.insert(
            &create(Hook::Versions, &tab(written_at(id), false, true))?,
            None,
        );
    }
    let mut tabs = Vec::new();
    for (index, version) in (0..).zip(&versions) {
        let active = usize::try_from(index) == Ok(current);
        let node = create(Hook::Version(index), &tab(version.at, active, false))?;
        bar.insert(&node, None);
        tabs.push(node);
    }
    root.insert(&bar, None);
    if unlogged {
        root.insert(
            &hinted(NOT_LOGGED, TextStyle::Muted, None, "text-sm")?,
            None,
        );
    }
    let page = create(
        Hook::Versions,
        &Component::Scroll(Scroll {
            max_height: Some(HEIGHT),
            columns: 1,
        }),
    )?;
    let text = body(&entry, &versions, current, diff)?;
    page.insert(&text, None);
    root.insert(&page, None);
    let dialog = open_dialog(
        &Dialog {
            title: TITLE.to_owned(),
            subtitle: None,
            size: DialogSize::Large,
        },
        &root,
        None,
    )
    .inspect_err(|err| write(Level::Warn, &format!("opening the edit history: {err:?}")))
    .ok()?;
    Some(Shown {
        _dialog: dialog,
        page,
        text,
        tabs,
        versions,
        entry,
        current,
        diff,
    })
}

fn tab(at: u64, active: bool, disabled: bool) -> Component {
    Component::Button(Button {
        active,
        disabled,
        ..parts::plain(&when(at), None, ButtonStyle::Pill)
    })
}

fn diff_switch(on: bool) -> Option<Node> {
    let tag = Hook::ShowDiff;
    let checkbox = Checkbox {
        label: SHOW_DIFF.to_owned(),
        checked: on,
    };
    Node::create_checkbox(tag.into(), &checkbox)
        .ok()
        .or_else(|| {
            create(
                tag,
                &Component::Toggle(Toggle {
                    label: SHOW_DIFF.to_owned(),
                    on,
                }),
            )
        })
}

fn body(entry: &Entry, versions: &[Version], index: usize, diff: bool) -> Option<Node> {
    let shown = versions.get(index)?;
    versions[index + 1..]
        .last()
        .filter(|_| diff)
        .and_then(|latest| diffs::painted(&shown.text, &latest.text, switch(SEPARATED_DIFFS)))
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
    drawn_text(text, TextStyle::Body, false)
}

pub fn event(tag: Hook, event: &UiEvent) {
    match (tag, event) {
        (Hook::Versions, UiEvent::Dismissed) => SHOWN.set(None),
        (Hook::Version(index), UiEvent::Press) => SHOWN.with_borrow_mut(|shown| {
            if let Some(shown) = shown {
                shown.pick(index);
            }
        }),
        (Hook::ShowDiff, UiEvent::Toggled(on)) => SHOWN.with_borrow_mut(|shown| {
            if let Some(shown) = shown {
                shown.diff = *on;
                shown.draw();
            }
        }),
        _ => {}
    }
}

impl Shown {
    fn draw(&mut self) {
        let Some(text) = body(&self.entry, &self.versions, self.current, self.diff) else {
            return;
        };
        self.page.remove(&self.text);
        self.page.insert(&text, None);
        self.text = text;
    }

    fn pick(&mut self, index: u32) {
        let Some(picked) = usize::try_from(index)
            .ok()
            .filter(|&index| index < self.versions.len())
        else {
            return;
        };
        self.current = picked;
        self.draw();
        for (at, (node, version)) in (0..).zip(self.tabs.iter().zip(&self.versions)) {
            let _ = node.update(&tab(version.at, at == index, false));
        }
    }
}
