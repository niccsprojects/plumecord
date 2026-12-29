use std::cell::{Cell as Flag, RefCell};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::drawing::RED;
use crate::entries::STATE;
use crate::events::{put_back, with_removed};
use crate::options::switch;
use crate::sunbird::plugin::host::defer;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Decorator, Rendered, decorate};
use crate::{Hook, Toggle, fields, host};

pub const DELETE_STYLE: &str = "deleteStyle";
pub const COLLAPSE: &str = "collapseDeleted";
const DEFAULT: &str = "default";
const TEXT: &str = "text";
const OVERLAY: &str = "overlay";
const WASH: u32 = 0x26F0_4747;
const RED_TEXT: u32 = 0x78F2_3F43;
const FOLDS_LIMIT: usize = 50;

thread_local! {
    static LOOK: RefCell<Option<(String, Decorator)>> = const { RefCell::new(None) };
    static PLAIN: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static FOLDS: RefCell<HashMap<u64, Switch>> = RefCell::new(HashMap::new());
    static REFUSED: Flag<bool> = const { Flag::new(false) };
}

pub fn style_spec() -> Spec {
    fields::select(
        DELETE_STYLE,
        "Look of deleted messages",
        "",
        &[
            (DEFAULT, "Red text and background"),
            (TEXT, "Red text"),
            (OVERLAY, "Red overlay"),
        ],
    )
}

pub fn restyle(on: bool) {
    let style = if on {
        fields::text_of(DELETE_STYLE)
    } else {
        DEFAULT.to_owned()
    };
    let place = match style.as_str() {
        TEXT => "message-text",
        OVERLAY => "message-row",
        _ => {
            LOOK.set(None);
            return;
        }
    };
    if LOOK.with_borrow(|look| look.as_ref().is_some_and(|(drawn, _)| *drawn == style)) {
        return;
    }
    let look = decorate(Hook::Look.into(), place, 1)
        .inspect_err(|err| write(Level::Warn, &format!("{place} is unavailable ({err:?})")))
        .ok();
    LOOK.set(look.map(|look| (style, look)));
}

pub fn redraw(id: Option<u64>) {
    LOOK.with_borrow(|look| {
        if let Some((_, look)) = look {
            look.invalidate(id);
        }
    });
}

pub fn tint(id: u64) -> Option<u32> {
    (LOOK.with_borrow(Option::is_none) && highlighted(id)).then_some(RED)
}

pub fn render(id: u64) -> Option<Rendered> {
    let color = LOOK.with_borrow(|look| match look {
        Some((style, _)) if style == OVERLAY => Some(WASH),
        Some(_) => Some(RED_TEXT),
        None => None,
    })?;
    highlighted(id).then_some(Rendered {
        pieces: Vec::new(),
        tint: Some(color),
    })
}

fn highlighted(id: u64) -> bool {
    PLAIN.with_borrow(|plain| !plain.contains(&id))
}

pub fn toggle_highlight(id: u64) {
    PLAIN.with_borrow_mut(|plain| {
        if !plain.remove(&id) {
            plain.insert(id);
        }
    });
    crate::redraw(Some(id));
}

pub fn fold_soon() {
    if switch(COLLAPSE) || FOLDS.with_borrow(|folds| !folds.is_empty()) {
        defer(Hook::Fold.into(), 0);
    }
}

pub fn fold() -> Vec<u64> {
    let on = switch(COLLAPSE) && host::wanted(Toggle::MessageLogger);
    let mut wanted = if on {
        STATE.with_borrow(|state| {
            state
                .held
                .keys()
                .filter(|id| {
                    state
                        .seen
                        .get(id)
                        .is_some_and(|entry| entry.deleted_at.is_some())
                })
                .copied()
                .collect::<Vec<_>>()
        })
    } else {
        Vec::new()
    };
    wanted.sort_unstable_by_key(|&id| Reverse(id));
    wanted.truncate(FOLDS_LIMIT);
    let wanted = wanted.into_iter().collect::<HashSet<_>>();
    FOLDS.with_borrow_mut(|folds| {
        let mut moved = folds
            .keys()
            .filter(|id| !wanted.contains(id))
            .copied()
            .collect::<Vec<_>>();
        folds.retain(|id, _| wanted.contains(id));
        for id in wanted {
            if folds.contains_key(&id) || REFUSED.get() {
                continue;
            }
            match take(&format!("fold-message-{id}")) {
                Ok(held) => {
                    folds.insert(id, held);
                    moved.push(id);
                }
                Err(err) => {
                    REFUSED.set(true);
                    write(
                        Level::Warn,
                        &format!("collapsing deleted messages is unavailable ({err:?})"),
                    );
                }
            }
        }
        moved
    })
}

pub fn fold_shown() {
    let moved = fold();
    let mut channels = HashSet::new();
    for id in moved {
        let Some((channel, guild, message)) = STATE.with_borrow(|state| {
            let entry = state.seen.get(&id)?;
            let message = entry.message.as_deref().and_then(Json::parse)?;
            Some((entry.channel?, entry.guild, message))
        }) else {
            continue;
        };
        if channels.insert(channel) {
            put_back(id, channel, guild, &with_removed(&message, None, &[]));
        }
    }
}
