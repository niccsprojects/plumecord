use crate::sunbird::plugin::entities::{Message, User};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Choice, MenuTarget, MessageAction, UiError, add_menu_action, add_message_action,
};

use crate::{
    ALWAYS_LOG, Hook, IGNORE_CHANNELS, IGNORE_GUILDS, IGNORE_USERS, excluded_id, ignore_list,
    menu_ignored, toggle_listed, window,
};

const TITLE: &str = "Message Logger";
const OPEN: &str = "Open Logs";
const KINDS: [&str; 3] = ["User", "Channel", "Server"];

fn submenu(labels: impl IntoIterator<Item = String>) -> MessageAction {
    MessageAction {
        row: Choice {
            label: TITLE.to_owned(),
            icon: Some(Icon::Mana("ClipboardList".to_owned())),
            danger: false,
        },
        priority: 0,
        conditional: false,
        children: rows(labels),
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
        match add_menu_action(
            Hook::LogMenu.into(),
            target,
            &submenu(labels(target, false, false)),
        ) {
            Ok(row) => held.push(row),
            Err(UiError::NotOnThisPlatform) => {}
            Err(err) => write(Level::Warn, &format!("{TITLE} is unavailable ({err:?})")),
        }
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

const fn ignored_in(target: MenuTarget) -> &'static str {
    match target {
        MenuTarget::User => IGNORE_USERS,
        MenuTarget::Channel => IGNORE_CHANNELS,
        MenuTarget::Guild => IGNORE_GUILDS,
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
    rows(labels(
        target,
        listed(ignored_in(target)),
        listed(ALWAYS_LOG),
    ))
}

pub async fn press(child: Option<u32>, target: MenuTarget, id: u64) {
    match child {
        Some(1) => window::open(&format!("{}:{id}", kind(target).to_lowercase())).await,
        Some(2) => {
            let key = ignored_in(target);
            toggle_listed(key, id).await;
            if excluded_id(&ignore_list(key), Some(id)) {
                unlist(ALWAYS_LOG, id).await;
            }
        }
        Some(3) => {
            toggle_listed(ALWAYS_LOG, id).await;
            if excluded_id(&ignore_list(ALWAYS_LOG), Some(id)) {
                unlist(ignored_in(target), id).await;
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
