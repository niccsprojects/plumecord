use std::collections::HashMap;

use crate::fields::text_of;
use crate::rules::{Replies, listed, mark, retyped};
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{
    Action, Choice, MenuAction, MenuTarget, add_menu_action, choose, toast,
};
use crate::{FromJson as _, Hook, ToJson as _, fields, incoming, rows};

const SILENCED: &str = "mutedUserIds";
pub const SHOW_SILENCED: &str = "showSilenced";
const ALWAYS: &str = "alwaysPingOnReply";
const ALLOWED: &str = "replyPingWhitelist";
const REFUSED: &str = "replyPingBlacklist";
const LISTS: [&str; 3] = [SILENCED, ALLOWED, REFUSED];
const MARKED: &str = "marked:";
const MOST_NAMES: usize = 200;
const NAMES: &str = "SELECT k, coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
    json_extract(CAST(v AS TEXT), '$.username')) FROM users \
    WHERE k IN (SELECT printf('%020d', value) FROM json_each(?))";

fn marked(key: &str) -> String {
    storage::get(&format!("{MARKED}{key}"))
        .and_then(|json| String::parse(&json))
        .unwrap_or_default()
}

fn keep(key: &str, marked: &str) -> bool {
    let name = format!("{MARKED}{key}");
    if marked.is_empty() {
        storage::delete(&name);
        return true;
    }
    storage::set(&name, &marked.to_owned().to_json())
        .inspect_err(|err| write(Level::Warn, &format!("saving {key}: {err:?}")))
        .is_ok()
}

fn list(key: &str) -> Vec<u64> {
    listed(&text_of(key), &marked(key))
}

fn put(key: &str, id: u64, on: bool) {
    if !keep(key, &mark(&text_of(key), &marked(key), id, on)) {
        toast("Couldn't save that");
    }
    incoming::learn_rules();
}

pub fn silenced() -> Vec<u64> {
    list(SILENCED)
}

pub fn replies() -> Replies {
    Replies {
        always: fields::is_on(ALWAYS),
        allowed: list(ALLOWED),
        refused: list(REFUSED),
    }
}

pub fn changed(key: &str) {
    if LISTS.contains(&key) {
        keep(key, &retyped(&marked(key)));
    }
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::text(
            SILENCED,
            "User IDs to silence",
            "Separated by commas. You can also right click a person",
            "",
        ),
        fields::button(
            SHOW_SILENCED,
            "People you silenced",
            "Shows their names. Press one to hear their pings again",
        ),
        fields::switch(
            ALWAYS,
            "Ping me for every reply",
            "Also when the other person turned the ping off",
            false,
        ),
        fields::text(
            ALLOWED,
            "Always ping me for replies from",
            "User IDs, separated by commas. You can also right click a person",
            "",
        ),
        fields::text(
            REFUSED,
            "Never ping me for replies from",
            "User IDs, separated by commas. This one wins over the two above",
            "",
        ),
    ]
}

fn row(label: &str, icon: &str, conditional: bool, children: &[&str]) -> MenuAction {
    MenuAction {
        conditional,
        children: children.iter().map(|label| choice(label)).collect(),
        ..rows::row(label, Some(icon))
    }
}

fn choice(label: &str) -> Choice {
    rows::row(label, None).row
}

fn offer(rows: &[(Hook, MenuAction)]) -> Vec<Action> {
    rows.iter()
        .filter_map(|(hook, row)| {
            add_menu_action((*hook).into(), MenuTarget::User, row)
                .inspect_err(|err| {
                    write(
                        Level::Info,
                        &format!("no row \"{}\" on people ({err:?})", row.row.label),
                    );
                })
                .ok()
        })
        .collect()
}

pub fn silence_rows() -> Vec<Action> {
    offer(&[
        (Hook::Silence, row("Silence pings", "BellSlash", true, &[])),
        (Hook::Hear, row("Hear pings again", "Bell", true, &[])),
    ])
}

pub fn reply_rows() -> Vec<Action> {
    offer(&[(
        Hook::ReplyPings,
        row(
            "Reply pings",
            "ArrowAngleLeftUp",
            true,
            &reply_labels(false, false),
        ),
    )])
}

const fn reply_labels(allowed: bool, refused: bool) -> [&'static str; 2] {
    [
        if allowed {
            "Stop always pinging me"
        } else {
            "Always ping me"
        },
        if refused {
            "Stop never pinging me"
        } else {
            "Never ping me"
        },
    ]
}

pub fn row_shown(hook: Hook, person: u64) -> bool {
    if current_user() == Some(person) {
        return false;
    }
    match hook {
        Hook::Silence => !silenced().contains(&person),
        Hook::Hear => silenced().contains(&person),
        _ => true,
    }
}

pub fn row_children(person: u64) -> Vec<Choice> {
    let rules = replies();
    reply_labels(
        rules.allowed.contains(&person),
        rules.refused.contains(&person),
    )
    .iter()
    .map(|label| choice(label))
    .collect()
}

pub fn row_pressed(hook: Hook, child: Option<u32>, person: u64) {
    match (hook, child) {
        (Hook::Silence, _) => put(SILENCED, person, true),
        (Hook::Hear, _) => put(SILENCED, person, false),
        (Hook::ReplyPings, Some(child)) => {
            let (key, other) = if child == 0 {
                (ALLOWED, REFUSED)
            } else {
                (REFUSED, ALLOWED)
            };
            let on = !list(key).contains(&person);
            put(key, person, on);
            if on && list(other).contains(&person) {
                put(other, person, false);
            }
        }
        _ => {}
    }
}

async fn names(people: &[u64]) -> HashMap<u64, String> {
    let ids = people
        .iter()
        .take(MOST_NAMES)
        .map(u64::to_string)
        .collect::<Vec<_>>();
    let Ok(found) = sql(NAMES.to_owned(), vec![format!("[{}]", ids.join(","))]).await else {
        return HashMap::new();
    };
    found
        .rows
        .into_iter()
        .filter_map(|row| match <[Field; 2]>::try_from(row).ok()? {
            [Field::Text(id), Field::Text(name)] => Some((id.parse().ok()?, name)),
            _ => None,
        })
        .collect()
}

pub async fn show_silenced() {
    let people = silenced();
    if people.is_empty() {
        toast("You silenced nobody");
        return;
    }
    let names = names(&people).await;
    let rows = people
        .iter()
        .map(|person| {
            let name = names.get(person).cloned();
            choice(&name.unwrap_or_else(|| person.to_string()))
        })
        .collect();
    let picked = choose(Some("Hear pings again from".to_owned()), None, rows).await;
    if let Some(&person) = picked
        .and_then(|at| usize::try_from(at).ok())
        .and_then(|at| people.get(at))
    {
        put(SILENCED, person, false);
        toast("You hear their pings again");
    }
}
