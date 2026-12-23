use std::cell::RefCell;

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Component, Dialog, DialogSize, Mounted, Node, Scroll, Space,
    TextStyle, open_dialog, toast,
};

use crate::window::{create, hinted, shown_text, stack, when};
use crate::{Entry, Hook, Names, STATE, learn_names, logged, names_in};

const TITLE: &str = "Message Edit History";
const NOT_LOGGED: &str = "The first version was not logged";
const HEIGHT: u32 = 420;
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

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
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

const fn written_at(id: u64) -> u64 {
    (id >> 22) + DISCORD_EPOCH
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

pub fn open(id: u64) {
    SHOWN.set(None);
    let Some((entry, versions)) = found(id) else {
        toast("No earlier version of this message was logged");
        return;
    };
    let mut names = Names::default();
    if let Some(snapshot) = entry.message.as_deref().and_then(Json::parse) {
        names_in(&snapshot, &mut names);
    }
    learn_names(names);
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
    let text = body(&entry, &versions[current].text)?;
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
    })
}

fn tab(at: u64, active: bool, disabled: bool) -> Component {
    Component::Button(Button {
        label: when(at),
        icon: None,
        style: ButtonStyle::Pill,
        active,
        disabled,
    })
}

fn body(entry: &Entry, text: &str) -> Option<Node> {
    let text = shown_text(entry, text);
    let text = if text.trim().is_empty() {
        "(empty)"
    } else {
        &text
    };
    hinted(text, TextStyle::Body, None, "message-body")
}

pub fn event(tag: Hook, event: &UiEvent) {
    match (tag, event) {
        (Hook::Versions, UiEvent::Dismissed) => SHOWN.set(None),
        (Hook::Version(index), UiEvent::Press) => SHOWN.with_borrow_mut(|shown| {
            if let Some(shown) = shown {
                shown.pick(index);
            }
        }),
        _ => {}
    }
}

impl Shown {
    fn pick(&mut self, index: u32) {
        let Some(text) = usize::try_from(index)
            .ok()
            .and_then(|index| self.versions.get(index))
            .and_then(|version| body(&self.entry, &version.text))
        else {
            return;
        };
        self.page.remove(&self.text);
        self.page.insert(&text, None);
        self.text = text;
        for (at, (node, version)) in (0..).zip(self.tabs.iter().zip(&self.versions)) {
            let _ = node.update(&tab(version.at, at == index, false));
        }
    }
}
