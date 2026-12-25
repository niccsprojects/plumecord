use crate::filters::excluded_id;
use crate::ignoring::{add_target_row, list_key, menu_row, toggle_listed};
use crate::options::{ALWAYS_LOG, ignore_list, menu_ignored};
use crate::sunbird::plugin::entities::{Message, User};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::ui::{Action, Choice, MenuTarget, MessageAction, add_message_action};
use crate::{Hook, window};

const TITLE: &str = "Message Logger";
const OPEN: &str = "Open Logs";
const KINDS: [&str; 3] = ["User", "Channel", "Server"];

fn submenu(labels: impl IntoIterator<Item = String>) -> MessageAction {
    MessageAction {
        conditional: false,
        children: rows(labels),
        ..menu_row(TITLE, Some("ClipboardList"), false)
    }
}

fn rows(labels: impl IntoIterator<Item = String>) -> Vec<Choice> {
    labels
        .into_iter()
        .map(|label| Choice {
            label,
            icon: None,
            danger: false,
        })
        .collect()
}

pub fn offer() -> Vec<Action> {
    let message = std::iter::once(OPEN.to_owned())
        .chain(KINDS.map(|kind| format!("Open Logs For {kind}")))
        .collect::<Vec<_>>();
    let mut held = add_message_action(Hook::LogMenu.into(), &submenu(message))
        .inspect_err(|err| write(Level::Warn, &format!("{TITLE} is unavailable ({err:?})")))
        .ok()
        .into_iter()
        .collect::<Vec<_>>();
    for target in [MenuTarget::User, MenuTarget::Channel, MenuTarget::Guild] {
        let action = submenu(labels(target, false, false));
        held.extend(add_target_row(Hook::LogMenu, target, &action));
    }
    held
}

const fn kind(target: MenuTarget) -> &'static str {
    match target {
        MenuTarget::User => KINDS[0],
        MenuTarget::Channel => KINDS[1],
        MenuTarget::Guild => KINDS[2],
    }
}

fn labels(target: MenuTarget, ignored: bool, always: bool) -> [String; 4] {
    let kind = kind(target);
    [
        OPEN.to_owned(),
        format!("Open Logs For {kind}"),
        if ignored {
            format!("Stop Ignoring {kind}")
        } else {
            format!("Ignore {kind}")
        },
        if always {
            format!("Stop Always Logging {kind}")
        } else {
            format!("Always Log {kind}")
        },
    ]
}

pub fn children(target: MenuTarget, id: u64) -> Vec<Choice> {
    let listed = |key: &str| excluded_id(&menu_ignored(key), Some(id));
    rows(labels(target, listed(list_key(target)), listed(ALWAYS_LOG)))
}

pub async fn press(child: Option<u32>, target: MenuTarget, id: u64) {
    match child {
        Some(1) => window::open(&format!("{}:{id}", kind(target).to_lowercase())).await,
        Some(2) => {
            let key = list_key(target);
            toggle_listed(key, id).await;
            if excluded_id(&ignore_list(key), Some(id)) {
                unlist(ALWAYS_LOG, id).await;
            }
        }
        Some(3) => {
            toggle_listed(ALWAYS_LOG, id).await;
            if excluded_id(&ignore_list(ALWAYS_LOG), Some(id)) {
                unlist(list_key(target), id).await;
            }
        }
        _ => window::open("").await,
    }
}

async fn unlist(key: &str, id: u64) {
    if excluded_id(&menu_ignored(key), Some(id)) {
        toggle_listed(key, id).await;
    }
}

pub async fn press_message(child: Option<u32>, message: &Message) {
    let filter = match child {
        Some(1) => message
            .author()
            .as_ref()
            .and_then(User::id)
            .map(|id| format!("user:{id}")),
        Some(2) => message.channel().map(|id| format!("channel:{id}")),
        Some(3) => message.guild().map(|id| format!("server:{id}")),
        _ => None,
    };
    window::open(&filter.unwrap_or_default()).await;
}
