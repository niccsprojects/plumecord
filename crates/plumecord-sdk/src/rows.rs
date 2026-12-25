#[macro_export]
macro_rules! rows {
    ($($host:tt)+) => {
        #[allow(dead_code)]
        mod rows {
            use $crate::Unavailable;

            use $($host)+::types::Icon;
            use $($host)+::ui::{
                Action, Choice, MenuTarget, MessageAction, add_menu_action, add_message_action,
            };

            pub fn row(label: &str, icon: Option<&str>) -> MessageAction {
                MessageAction {
                    row: Choice {
                        label: label.to_owned(),
                        icon: icon.map(|icon| Icon::Mana(icon.to_owned())),
                        danger: false,
                    },
                    priority: 0,
                    conditional: true,
                    children: Vec::new(),
                }
            }

            pub fn message(
                tag: impl Into<u32>,
                label: &str,
                icon: &str,
            ) -> Result<Action, Unavailable> {
                add_message_action(tag.into(), &row(label, Some(icon))).map_err(|err| {
                    Unavailable(format!(
                        "the message menu was not found in this Discord build ({})",
                        err.name()
                    ))
                })
            }

            pub fn menu(
                tag: impl Into<u32>,
                target: MenuTarget,
                label: &str,
                icon: &str,
            ) -> Result<Action, Unavailable> {
                add_menu_action(tag.into(), target, &row(label, Some(icon))).map_err(|err| {
                    let on = match target {
                        MenuTarget::User => "a person",
                        MenuTarget::Channel => "a channel",
                        MenuTarget::Guild => "a server",
                    };
                    Unavailable(format!(
                        "the menu on {on} was not found in this Discord build ({})",
                        err.name()
                    ))
                })
            }
        }
    };
}
