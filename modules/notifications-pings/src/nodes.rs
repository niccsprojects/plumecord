use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{Align, ButtonStyle, Component, Node, Space, TextStyle};
use crate::{Hook, parts};

pub use crate::parts::hint;

pub fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component)
        .inspect_err(|err| write(Level::Warn, &format!("drawing a keyword window: {err:?}")))
        .ok()
}

pub fn text(value: &str, style: TextStyle, color: Option<u32>, hints: &[&str]) -> Option<Node> {
    create(Hook::Window, &parts::text(value, style, color)).map(|node| hint(node, hints))
}

pub fn root(tag: Hook) -> Option<Node> {
    create(tag, &parts::column(Space::Md, Align::Stretch))
}

pub fn column(gap: Space, align: Align) -> Option<Node> {
    create(Hook::Window, &parts::column(gap, align))
}

pub fn row(gap: Space, wrap: bool) -> Option<Node> {
    create(Hook::Window, &parts::row(gap, wrap))
}

pub fn button(label: &str, icon: Option<Icon>, style: ButtonStyle, tag: Hook) -> Option<Node> {
    create(tag, &Component::Button(parts::plain(label, icon, style)))
}
