#[macro_export]
macro_rules! parts {
    ($($host:tt)+) => {
        #[allow(dead_code)]
        mod parts {
            use $($host)+::types::Icon;
            use $($host)+::ui::{
                Align, Button, ButtonStyle, Component, Input, InputStyle, Node, Space, Stack, Text,
                TextStyle, mount,
            };

            pub const fn stack(gap: Space, align: Align) -> Stack {
                Stack {
                    gap,
                    align,
                    wrap: false,
                }
            }

            pub const fn column(gap: Space, align: Align) -> Component {
                Component::Column(stack(gap, align))
            }

            pub const fn row(gap: Space, wrap: bool) -> Component {
                Component::Row(Stack {
                    gap,
                    align: Align::Center,
                    wrap,
                })
            }

            pub fn text(value: &str, style: TextStyle, color: Option<u32>) -> Component {
                Component::Text(Text {
                    value: value.to_owned(),
                    style,
                    color,
                })
            }

            pub fn button(label: &str, style: ButtonStyle) -> Component {
                Component::Button(plain(label, None, style))
            }

            pub fn glyph(label: &str, icon: Icon, style: ButtonStyle) -> Component {
                Component::Button(plain(label, Some(icon), style))
            }

            pub fn plain(label: &str, icon: Option<Icon>, style: ButtonStyle) -> Button {
                Button {
                    label: label.to_owned(),
                    icon,
                    style,
                    active: false,
                    disabled: false,
                }
            }

            pub fn field(initial: &str, placeholder: &str) -> Component {
                Component::Input(Input {
                    initial: initial.to_owned(),
                    placeholder: placeholder.to_owned(),
                    style: InputStyle::Plain,
                    multiline: false,
                })
            }

            pub fn hint(node: Node, names: &[&str]) -> Node {
                for name in names {
                    mark(&node, name);
                }
                node
            }

            pub fn mark(node: &Node, name: &str) {
                let _ = mount(&format!("hint:{name}"), node);
            }
        }
    };
}
