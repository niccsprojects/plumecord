use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use plumecord_sdk::AccountScope;

use crate::cache::{cell_text, rows};
use crate::entries::{Forgotten, HeldRow, STATE, drop_entry, has_history, logged, remove};
use crate::ignoring::{add_menu_row, add_target_row, menu_row};
use crate::keeping::take_down_all;
use crate::rules::shown_to;
use crate::saving::{changed, ensure_account, new_save};
use crate::sunbird::plugin::host::{current_user, defer};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, MenuTarget};
use crate::{Hook, redraw, versions};

const CLOCK: &str = "Clock";
const CLEAR_HISTORY: &str = "Clear History";
const REMOVE_DELETED: &str = "Remove from View and Log";
const TOGGLE_HIGHLIGHT: &str = "Toggle Deleted Highlight";
const DIFFS_OFF: &str = "Disable Diff View";
const DIFFS_ON: &str = "Enable Diff View";
const CLEAR_LOG: &str = "Clear Message Log";
const DIRECT_CHANNELS: &str = "SELECT json_extract(CAST(v AS TEXT), '$.recipient_ids[0]'), json_extract(CAST(v AS TEXT), '$.id') FROM channels WHERE k GLOB '00000000000000000000:*' AND json_extract(CAST(v AS TEXT), '$.type') = 1";

pub struct Rows {
    _actions: Vec<Action>,
    _held: Vec<Switch>,
}

thread_local! {
    static DIRECT: RefCell<AccountScope<HashMap<u64, u64>>> = const { RefCell::new(AccountScope::new()) };
    static LOOKED_FOR: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
}

pub fn offer() -> Rows {
    let mut actions = Vec::new();
    let mut held = Vec::new();
    for (row, button, label) in [
        (Hook::ClearHistory, Hook::BarHistory, CLEAR_HISTORY),
        (Hook::RemoveDeleted, Hook::BarDeleted, REMOVE_DELETED),
    ] {
        actions.extend(add_menu_row(row, label, Some(CLOCK), true));
        hold("hover-action", button, label, &mut actions, &mut held);
    }
    actions.extend(add_menu_row(
        Hook::Highlight,
        TOGGLE_HIGHLIGHT,
        Some("Eye"),
        false,
    ));
    for (tag, label) in [(Hook::DiffsOff, DIFFS_OFF), (Hook::DiffsOn, DIFFS_ON)] {
        actions.extend(add_menu_row(tag, label, None, false));
    }
    hold(
        "edited-action",
        Hook::Edits,
        "Edit History",
        &mut actions,
        &mut held,
    );
    for target in [MenuTarget::User, MenuTarget::Channel] {
        let action = menu_row(CLEAR_LOG, Some(CLOCK), true);
        actions.extend(add_target_row(Hook::ClearLogged, target, &action));
    }
    Rows {
        _actions: actions,
        _held: held,
    }
}

fn hold(place: &str, tag: Hook, label: &str, actions: &mut Vec<Action>, held: &mut Vec<Switch>) {
    match take(&format!("{place}-{}", u32::from(tag))) {
        Ok(switch) => {
            held.push(switch);
            actions.extend(add_menu_row(tag, label, Some(CLOCK), false));
        }
        Err(err) => write(Level::Info, &format!("{place} is unavailable ({err:?})")),
    }
}

pub fn shown(tag: Hook, id: u64) -> bool {
    let deleted = match tag {
        Hook::RemoveDeleted | Hook::BarDeleted | Hook::Highlight => true,
        Hook::ClearHistory | Hook::BarHistory => false,
        Hook::DiffsOff | Hook::DiffsOn => return versions::diff_row(tag, id),
        _ => return false,
    };
    logged(id)
        && STATE.with_borrow(|state| {
            state
                .seen
                .get(&id)
                .is_some_and(|entry| entry.deleted_at.is_some() == deleted)
        })
}

pub fn press(tag: Hook, id: u64) {
    if !shown(tag, id) {
        return;
    }
    remove(id);
}

fn channel_of(target: MenuTarget, id: u64) -> Option<u64> {
    match target {
        MenuTarget::Channel => Some(id),
        MenuTarget::User => DIRECT
            .with_borrow_mut(|direct| {
                direct.with_front(current_user(), |_, chats| chats.get(&id).copied())
            })
            .flatten(),
        MenuTarget::Guild => None,
    }
}

fn kept_in(channel: u64) -> Vec<u64> {
    STATE.with_borrow(|state| {
        state
            .seen
            .iter()
            .filter(|(_, entry)| {
                entry.channel == Some(channel)
                    && has_history(entry)
                    && shown_to(entry.owner, state.account)
            })
            .map(|(id, _)| *id)
            .collect()
    })
}

pub fn offered(target: MenuTarget, id: u64) -> bool {
    ensure_account();
    if let Some(channel) = channel_of(target, id) {
        return !kept_in(channel).is_empty();
    }
    if matches!(target, MenuTarget::User) && !unknown_chats().is_empty() {
        defer(Hook::DirectChats.into(), 0);
    }
    false
}

pub fn clear(target: MenuTarget, id: u64) {
    let ids = channel_of(target, id).map_or_else(Vec::new, kept_in);
    if !ids.is_empty() {
        forget_all(&ids);
    }
}

pub fn forget_all(ids: &[u64]) {
    let deleted = ids
        .iter()
        .filter_map(|&id| match drop_entry(id) {
            Forgotten::Deleted { channel, guild } => Some(HeldRow {
                id,
                channel: channel?,
                guild,
                owner: None,
            }),
            _ => None,
        })
        .collect::<Vec<_>>();
    STATE.with_borrow_mut(|state| {
        for row in &deleted {
            state.held.remove(&row.id);
        }
    });
    take_down_all(&deleted);
    redraw(None);
    new_save();
    changed();
}

fn unknown_chats() -> HashSet<u64> {
    LOOKED_FOR.with_borrow(|looked_for| {
        STATE.with_borrow(|state| {
            state
                .seen
                .values()
                .filter(|entry| entry.guild.is_none() && has_history(entry))
                .filter_map(|entry| entry.channel)
                .filter(|channel| !looked_for.contains(channel))
                .collect()
        })
    })
}

pub async fn learn_chats() {
    let front = current_user();
    let unknown = unknown_chats();
    if unknown.is_empty() || front.is_none() {
        return;
    }
    LOOKED_FOR.with_borrow_mut(|looked_for| looked_for.extend(unknown));
    let found = rows(DIRECT_CHANNELS.to_owned(), Vec::new())
        .await
        .iter()
        .filter_map(|row| {
            Some((
                cell_text(row.first())?.parse().ok()?,
                cell_text(row.get(1))?.parse().ok()?,
            ))
        })
        .collect::<HashMap<u64, u64>>();
    if current_user() == front {
        let _ =
            DIRECT.with_borrow_mut(|direct| direct.with_front(front, |_, chats| *chats = found));
    }
}
