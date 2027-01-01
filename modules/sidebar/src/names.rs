use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Spec, Value, set};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, MenuTarget, add_menu_action, current_place, toast};
use crate::{Hook, fields, rows};

const PLAIN: &str = "plain-channel-names";
const SPACED: &str = "spaced-channel-names";
const KEPT: &str = "channel-name-kept-";
const SPACES: &str = "nameSpaces";
const LEFT: &str = "namesLeft";
const NOT_FOUND: &str = "The channel names were not found in this Discord version";
const ROWS: [(Hook, &str); 2] = [
    (Hook::KeepName, "Keep Original Name"),
    (Hook::CleanName, "Clean Up Name"),
];

#[derive(Default)]
struct Names {
    plain: Option<Switch>,
    spaced: Option<Switch>,
    left: BTreeMap<u64, Switch>,
    menu: Vec<Action>,
}

thread_local! {
    static NAMES: RefCell<Names> = RefCell::default();
}

pub fn settings() -> [Spec; 2] {
    [
        fields::switch(
            SPACES,
            "Spaces instead of hyphens",
            "Shows voice chat rules for voice-chat-rules",
            false,
        ),
        fields::text(
            LEFT,
            "Leave these alone",
            "Channel IDs, separated by commas. Or right-click a channel and pick Keep Original Name",
            "",
        ),
    ]
}

fn left() -> BTreeSet<u64> {
    fields::text_of(LEFT)
        .split(|letter: char| letter == ',' || letter.is_whitespace())
        .filter_map(|id| id.parse().ok())
        .collect()
}

pub fn found() -> Result<(), String> {
    take(PLAIN).map(drop).map_err(|_| NOT_FOUND.to_owned())
}

pub fn sync(on: bool) {
    if !on {
        NAMES.take();
        return;
    }
    let left = left();
    NAMES.with_borrow_mut(|names| {
        names.left.retain(|id, _| left.contains(id));
        for id in left {
            if !names.left.contains_key(&id)
                && let Ok(held) = take(&format!("{KEPT}{id}"))
            {
                names.left.insert(id, held);
            }
        }
        if !fields::is_on(SPACES) {
            names.spaced = None;
        } else if names.spaced.is_none() {
            names.spaced = take(SPACED).ok();
        }
        if names.plain.is_none() {
            names.plain = take(PLAIN).ok();
        }
        if names.menu.is_empty() {
            names.menu = menu();
        }
    });
}

fn menu() -> Vec<Action> {
    ROWS.iter()
        .filter_map(|&(hook, label)| {
            add_menu_action(hook.into(), MenuTarget::Channel, &rows::row(label, None))
                .inspect_err(|err| write(Level::Info, &format!("names: no row ({})", err.name())))
                .ok()
        })
        .collect()
}

pub fn row_shown(hook: Hook, channel: u64) -> bool {
    current_place().guild.is_some() && left().contains(&channel) == (hook == Hook::CleanName)
}

pub fn keep(channel: u64, keeps: bool) {
    let mut left = left();
    let changed = if keeps {
        left.insert(channel)
    } else {
        left.remove(&channel)
    };
    let list = left.iter().map(u64::to_string).collect::<Vec<_>>();
    if changed && !set(LEFT, &Value::Text(list.join(", "))) {
        toast("Couldn't save that");
    }
}
