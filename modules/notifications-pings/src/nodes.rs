use crate::Hook;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Component, Node, Space, Stack, Text, TextStyle, mount,
};

pub fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component)
        .inspect_err(|err| write(Level::Warn, &format!("drawing a keyword window: {err:?}")))
        .ok()
}

pub fn hint(node: Node, names: &[&str]) -> Node {
    for name in names {
        let _ = mount(&format!("hint:{name}"), &node);
    }
    node
}

pub fn text(value: &str, style: TextStyle, color: Option<u32>, hints: &[&str]) -> Option<Node> {
    let text = Component::Text(Text {
        value: value.to_owned(),
        style,
        color,
    });
    create(Hook::Window, &text).map(|node| hint(node, hints))
}

pub fn root(tag: Hook) -> Option<Node> {
    create(
        tag,
        &Component::Column(Stack {
            gap: Space::Md,
            align: Align::Stretch,
            wrap: false,
        }),
    )
}

pub fn column(gap: Space, align: Align) -> Option<Node> {
    create(
        Hook::Window,
        &Component::Column(Stack {
            gap,
            align,
            wrap: false,
        }),
    )
}

pub fn row(gap: Space, wrap: bool) -> Option<Node> {
    create(
        Hook::Window,
        &Component::Row(Stack {
            gap,
            align: Align::Center,
            wrap,
        }),
    )
}

pub fn button(label: &str, icon: Option<Icon>, style: ButtonStyle, tag: Hook) -> Option<Node> {
    create(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon,
            style,
            active: false,
            disabled: false,
        }),
    )
}
