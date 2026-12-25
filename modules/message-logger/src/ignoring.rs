use crate::filters::excluded_id;
use crate::options::{
    IGNORE_CHANNELS, IGNORE_GUILDS, IGNORE_USERS, IGNORED, ignore_list, menu_ignored,
};
use crate::rules::toggled;
use crate::saving::save;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{
    Action, MenuTarget, MessageAction, UiError, add_menu_action, add_message_action, toast,
};
use crate::{Hook, ToJson as _, redraw, rows, window_on};

pub fn menu_row(label: &str, icon: Option<&str>, danger: bool) -> MessageAction {
    let mut action = rows::row(label, icon);
    action.row.danger = danger;
    action
}

pub fn add_menu_row(tag: Hook, label: &str, icon: Option<&str>, danger: bool) -> Option<Action> {
    add_message_action(tag.into(), &menu_row(label, icon, danger))
        .inspect_err(|err| {
            write(
                Level::Warn,
                &format!("message menu is unavailable ({err:?})"),
            );
        })
        .ok()
}

pub fn add_target_row(tag: Hook, target: MenuTarget, action: &MessageAction) -> Option<Action> {
    match add_menu_action(tag.into(), target, action) {
        Ok(row) => return Some(row),
        Err(UiError::NotOnThisPlatform) => {}
        Err(err) => write(
            Level::Warn,
            &format!("{} is unavailable ({err:?})", action.row.label),
        ),
    }
    None
}

pub fn add_ignore_rows() -> Vec<Action> {
    let mut rows = Vec::new();
    for target in [MenuTarget::User, MenuTarget::Channel, MenuTarget::Guild] {
        for (tag, label, icon) in [
            (Hook::Unignore, "Stop ignoring in Message Logger", "Eye"),
            (Hook::Ignore, "Ignore in Message Logger", "EyeSlash"),
        ] {
            let action = menu_row(label, Some(icon), false);
            rows.extend(add_target_row(tag, target, &action));
        }
    }
    rows
}

pub const fn list_key(target: MenuTarget) -> &'static str {
    match target {
        MenuTarget::User => IGNORE_USERS,
        MenuTarget::Channel => IGNORE_CHANNELS,
        MenuTarget::Guild => IGNORE_GUILDS,
    }
}

pub fn ignore_shown(tag: Hook, target: MenuTarget, id: u64) -> bool {
    if window_on() {
        return false;
    }
    let key = list_key(target);
    match tag {
        Hook::Ignore => !excluded_id(&ignore_list(key), Some(id)),
        Hook::Unignore => excluded_id(&menu_ignored(key), Some(id)),
        _ => false,
    }
}

pub async fn toggle_listed(key: &str, id: u64) {
    let list = toggled(&menu_ignored(key), id);
    if let Err(err) = storage::set(&format!("{IGNORED}{key}"), &list.to_json()) {
        write(Level::Warn, &format!("saving the ignore list: {err:?}"));
        toast("Couldn't save the ignore list");
        return;
    }
    redraw(None);
    save().await;
}
