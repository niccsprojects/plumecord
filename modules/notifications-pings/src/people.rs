use std::collections::HashMap;

use crate::rules::{Replies, listed, mark, retyped};
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Choice, MenuAction, MenuTarget, add_menu_action, choose, toast,
};
use crate::{FromJson as _, Hook, ToJson as _, gone, incoming};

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

fn typed(key: &str) -> String {
    match setting(key) {
        Value::Text(text) => text,
        _ => String::new(),
    }
}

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
    listed(&typed(key), &marked(key))
}

fn put(key: &str, id: u64, on: bool) {
    if !keep(key, &mark(&typed(key), &marked(key), id, on)) {
        toast("Couldn't save that");
    }
    incoming::learn_rules();
}

pub fn silenced() -> Vec<u64> {
    list(SILENCED)
}

pub fn replies() -> Replies {
    Replies {
        always: gone::switch(ALWAYS),
        allowed: list(ALLOWED),
        refused: list(REFUSED),
    }
}

pub fn changed(key: &str) {
    if LISTS.contains(&key) {
        keep(key, &retyped(&marked(key)));
    }
}

fn text(key: &str, title: &str, description: &str) -> Spec {
    Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Text(String::new()),
    }
}

pub fn settings() -> Vec<Spec> {
    vec![
        text(
            SILENCED,
            "User IDs to silence",
            "Separated by commas. You can also right click a person",
        ),
        Spec {
            key: SHOW_SILENCED.to_owned(),
            title: "People you silenced".to_owned(),
            description: Some("Shows their names. Press one to hear their pings again".to_owned()),
            kind: Kind::Button(None),
        },
        Spec {
            key: ALWAYS.to_owned(),
            title: "Ping me for every reply".to_owned(),
            description: Some("Also when the other person turned the ping off".to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: false,
                holds: None,
            }),
        },
        text(
            ALLOWED,
            "Always ping me for replies from",
            "User IDs, separated by commas. You can also right click a person",
        ),
        text(
            REFUSED,
            "Never ping me for replies from",
            "User IDs, separated by commas. This one wins over the two above",
        ),
    ]
}

fn row(label: &str, icon: &str, conditional: bool, children: &[&str]) -> MenuAction {
    MenuAction {
        row: choice(label, Some(icon)),
        priority: 0,
        conditional,
        children: children.iter().map(|label| choice(label, None)).collect(),
    }
}

fn choice(label: &str, icon: Option<&str>) -> Choice {
    Choice {
        label: label.to_owned(),
        icon: icon.map(|icon| Icon::Mana(icon.to_owned())),
        danger: false,
    }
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
    .map(|label| choice(label, None))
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
            choice(&name.unwrap_or_else(|| person.to_string()), None)
        })
        .collect();
    let picked = choose(Some("People you silenced".to_owned()), None, rows).await;
    if let Some(&person) = picked
        .and_then(|at| usize::try_from(at).ok())
        .and_then(|at| people.get(at))
    {
        put(SILENCED, person, false);
        toast("You hear their pings again");
    }
}
