use crate::Hook;
use crate::parts;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{Align, ButtonStyle, Component, Node, Scroll, Space, TextStyle};

pub fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component)
        .inspect_err(|err| write(Level::Warn, &format!("drawing a window: {err:?}")))
        .ok()
}

pub fn text(value: &str, style: TextStyle, hints: &[&str]) -> Option<Node> {
    create(Hook::Part, &parts::text(value, style, None)).map(|node| parts::hint(node, hints))
}

pub fn muted(value: &str) -> Option<Node> {
    text(value, TextStyle::Muted, &["text-sm"])
}

pub fn column(gap: Space) -> Option<Node> {
    create(Hook::Part, &parts::column(gap, Align::Stretch))
}

pub fn row(gap: Space) -> Option<Node> {
    create(Hook::Part, &parts::row(gap, false))
}

pub fn button(label: &str, style: ButtonStyle, tag: Hook) -> Option<Node> {
    create(tag, &parts::button(label, style))
}

pub fn scroll(max_height: Option<u32>, columns: u8, hint: &str) -> Option<Node> {
    let scroll = Component::Scroll(Scroll {
        max_height,
        columns,
    });
    create(Hook::Part, &scroll).map(|node| parts::hint(node, &[hint]))
}

pub fn folder_tile(hints: &[&str]) -> Option<Node> {
    let icon = Component::Icon(Icon::Mana("Folder".to_owned()));
    create(Hook::Part, &icon).map(|node| parts::hint(node, hints))
}
