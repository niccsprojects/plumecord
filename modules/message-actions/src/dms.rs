use std::cell::RefCell;

use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, toast};
use crate::{Hook, ToJson, Toggle, hiding, is_on, person_row};

pub const SHOW_HIDDEN: &str = "showHiddenDms";
const MOST: usize = 200;
const DM_WITH: &str = "SELECT json_extract(CAST(v AS TEXT), '$.id') FROM channels WHERE k GLOB '00000000000000000000:*' AND json_extract(CAST(v AS TEXT), '$.type') = 1 AND json_extract(CAST(v AS TEXT), '$.recipient_ids[0]') = ?";
const ROWS: [(Hook, &str, &str); 4] = [
    (Hook::HideDm, "Hide DM", "EyeSlash"),
    (Hook::UnhideDm, "Unhide DM", "Eye"),
    (Hook::ShowDms, "Show Hidden DMs", "Eye"),
    (Hook::VeilDms, "Hide Hidden DMs", "EyeSlash"),
];

pub struct Hooks {
    _rows: Vec<(Action, Switch)>,
}

struct Hidden {
    account: u64,
    user: u64,
    channel: u64,
    switch: Option<Switch>,
}

#[derive(Default)]
struct Dms {
    hidden: Vec<Hidden>,
    loaded: Vec<u64>,
    shown: bool,
}

impl Dms {
    fn of(&self, account: u64) -> impl Iterator<Item = &Hidden> {
        self.hidden.iter().filter(move |dm| dm.account == account)
    }

    fn add(&mut self, account: u64, user: u64, channel: u64) {
        if self.of(account).any(|dm| dm.channel == channel) {
            return;
        }
        if self.of(account).count() >= MOST
            && let Some(oldest) = self.hidden.iter().position(|dm| dm.account == account)
        {
            self.hidden.remove(oldest);
        }
        self.hidden.push(Hidden {
            account,
            user,
            channel,
            switch: None,
        });
    }

    fn apply(&mut self, front: Option<u64>) -> bool {
        if front.is_none_or(|front| self.of(front).next().is_none()) {
            self.shown = false;
        }
        let shown = self.shown;
        let mut held = true;
        for dm in &mut self.hidden {
            if shown || Some(dm.account) != front {
                dm.switch = None;
            } else if dm.switch.is_none() {
                dm.switch = switch(dm.channel);
                held &= dm.switch.is_some();
            }
        }
        held
    }
}

thread_local! {
    static DMS: RefCell<Dms> = RefCell::new(Dms::default());
}

fn key(user: u64) -> String {
    format!("hiddenDms:{user}")
}

fn switch(channel: u64) -> Option<Switch> {
    take(&format!("hidden-dm-{channel}")).ok()
}

pub fn hooks() -> Option<Hooks> {
    let rows = switch(0).and_then(|_| {
        ROWS.iter()
            .map(|&(hook, label, icon)| {
                let place = take(&format!(
                    "place-row-{}-before-close-dm-only",
                    u32::from(hook)
                ))
                .ok()?;
                Some((person_row(hook, label, icon, true, 0).ok()?, place))
            })
            .collect::<Option<Vec<_>>>()
    });
    if rows.is_none() {
        write(
            Level::Info,
            "hide: this Discord build has no place for Hide DM",
        );
    }
    rows.map(|rows| Hooks { _rows: rows })
}

pub fn row_shown(hook: Hook, user: u64) -> bool {
    let Some(account) = current_user() else {
        return false;
    };
    DMS.with_borrow(|dms| {
        let hidden = dms.of(account).any(|dm| dm.user == user);
        let any = dms.of(account).next().is_some();
        match hook {
            Hook::HideDm => !hidden,
            Hook::UnhideDm => hidden,
            Hook::ShowDms => any && !dms.shown,
            Hook::VeilDms => any && dms.shown,
            _ => false,
        }
    })
}

pub fn save() {
    let Some(account) = current_user() else {
        return;
    };
    let list = DMS.with_borrow(|dms| {
        dms.of(account)
            .map(|dm| format!("{}:{}", dm.user, dm.channel))
            .collect::<Vec<_>>()
            .join(",")
    });
    if !hiding::keeps() || list.is_empty() {
        storage::delete(&key(account));
    } else if storage::set(&key(account), &list.to_json()).is_err() {
        write(Level::Warn, "hide: the list of hidden DMs was not saved");
    }
}

fn saved(account: u64) -> Vec<(u64, u64)> {
    storage::get(&key(account))
        .and_then(|text| Json::parse(&text)?.text())
        .unwrap_or_default()
        .split(',')
        .filter_map(|dm| {
            let (user, channel) = dm.split_once(':')?;
            Some((user.parse().ok()?, channel.parse().ok()?))
        })
        .collect()
}

pub fn sync() {
    if !is_on(Toggle::HideMessages) {
        DMS.take();
        return;
    }
    let front = current_user();
    DMS.with_borrow_mut(|dms| {
        if let Some(account) = front.filter(|account| !dms.loaded.contains(account)) {
            dms.loaded.push(account);
            if hiding::keeps() {
                for (user, channel) in saved(account) {
                    dms.add(account, user, channel);
                }
            }
        }
        dms.apply(front);
    });
}

async fn channel_with(user: u64) -> Option<u64> {
    let found = sql(DM_WITH.to_owned(), vec![user.to_string()])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("hide: looking for the DM: {err:?}")))
        .ok()?;
    match found.rows.first()?.first()? {
        Cell::Text(id) => id.parse().ok(),
        _ => None,
    }
}

pub async fn hide(user: u64) {
    let front = current_user();
    let channel = channel_with(user).await;
    if current_user() != front {
        return;
    }
    let hidden = front.zip(channel).is_some_and(|(account, channel)| {
        DMS.with_borrow_mut(|dms| {
            dms.add(account, user, channel);
            let held = dms.apply(front);
            if !held {
                dms.hidden
                    .retain(|dm| (dm.account, dm.channel) != (account, channel));
            }
            held
        })
    });
    if hidden {
        save();
    } else {
        toast("Couldn't hide the DM");
    }
}

pub fn unhide(user: u64) {
    let front = current_user();
    DMS.with_borrow_mut(|dms| {
        dms.hidden
            .retain(|dm| Some(dm.account) != front || dm.user != user);
        dms.apply(front);
    });
    save();
}

pub fn show(shown: bool) {
    DMS.with_borrow_mut(|dms| {
        dms.shown = shown;
        dms.apply(current_user());
    });
}

pub fn turn() {
    let shown = DMS.with_borrow(|dms| dms.shown);
    show(!shown);
    toast(if shown {
        "Hidden DMs are out of the list again"
    } else if DMS.with_borrow(|dms| dms.shown) {
        "Hidden DMs show in the list"
    } else {
        "No hidden DMs"
    });
}
