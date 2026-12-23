use std::cell::RefCell;

use plumecord_sdk::Unavailable;

use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Choice as Pick, Kind, Select, Spec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, insert_composer, toast};
use crate::{Hook, Toggle, actions, in_hover_bar, is_on, message_row};

const PING: &str = "shouldMention";
const NO_PING: &str = "off";

thread_local! {
    static SILENT: RefCell<Option<Switch>> = const { RefCell::new(None) };
}

pub fn settings() -> Vec<Spec> {
    let pick = |value: &str, label: &str| Pick {
        value: value.to_owned(),
        label: label.to_owned(),
    };
    vec![Spec {
        key: PING.to_owned(),
        title: "Ping when replying".to_owned(),
        description: Some("For replies you start with the keys".to_owned()),
        kind: Kind::Select(Select {
            options: vec![pick("default", "As Discord does"), pick(NO_PING, "Never")],
            default: "default".to_owned(),
        }),
    }]
}

pub fn all_buttons() -> Result<Switch, Unavailable> {
    take("show-all-message-buttons").map_err(|_| {
        Unavailable::from("the buttons over messages were not found in this Discord build")
    })
}

pub fn pin_at_once() -> Result<Switch, Unavailable> {
    take("skip-pin-confirm")
        .map_err(|_| Unavailable::from("pinning was not found in this Discord build, so it asks"))
}

pub fn reply_keys() -> Result<Switch, Unavailable> {
    take("quick-reply").map_err(|_| {
        Unavailable::from("replying with the keys was not found in this Discord build")
    })
}

pub fn mention_button() -> Result<(Action, [Option<Switch>; 2]), String> {
    let button = message_row(Hook::Mention, "Quick Mention", "At")?;
    let writable = take(&format!("hover-to-reply-{}", u32::from(Hook::Mention)))
        .inspect_err(|_| {
            write(
                Level::Info,
                "quick mention: also shows where you may not write",
            );
        })
        .ok();
    Ok((button, [in_hover_bar(Hook::Mention), writable]))
}

pub fn sync() {
    let silent = is_on(Toggle::QuickReply)
        && matches!(setting(PING), Value::Text(picked) if picked == NO_PING);
    SILENT.with_borrow_mut(|held| {
        if !silent {
            *held = None;
        } else if held.is_none() {
            *held = take("quick-reply-no-ping")
                .inspect_err(|_| {
                    write(Level::Warn, "quick reply: replies ping, as Discord does");
                })
                .ok();
        }
    });
}

fn author(message: &Message) -> Option<u64> {
    message.author()?.id()
}

pub fn can_mention(message: &Message) -> bool {
    author(message).is_some()
}

pub fn mention(message: &Message) {
    let Some(user) = author(message) else {
        return;
    };
    if insert_composer(&format!("{} ", actions::mention(user))).is_err() {
        toast("Couldn't type into the message box");
    }
}
