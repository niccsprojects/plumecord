use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::incoming::{EVERY, Hooks};
use crate::rules::{OnePing, Unread, ids};
use crate::sunbird::plugin::discord::{
    Endpoint, Interceptor, Method, Pattern, Request, Route, observe,
};
use crate::sunbird::plugin::gateway::{Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, defer, sleep};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{
    Choice, Kind, Select, Spec, SwitchSpec, Value, get as setting,
};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::{Hook, gone};

const SOUND: &str = "message-sound";
const AFFECTED: &str = "channelToAffect";
const BOTH: &str = "both_dms";
const PEOPLE: &str = "user_dm";
const GROUPS: &str = "group_dm";
const MENTIONS: &str = "allowMentions";
const EVERYONE: &str = "allowEveryone";
const NEVER: &str = "ignoreUsers";
const CHANNELS: &str = "/channels/";
const MESSAGES: &str = "/messages/";
const ACK: &str = "/ack";
const BULK: &str = "/read-states/ack-bulk";
const SETTLE_MS: u32 = 3_000;
const UNREAD: &str = "SELECT substr(c.k, -20), \
    CAST(json_extract(CAST(r.v AS TEXT), '$.ack_message_id') AS INTEGER), \
    max(coalesce(CAST(json_extract(CAST(r.v AS TEXT), '$.last_message_id') AS INTEGER), 0), \
        coalesce(CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS INTEGER), 0)) \
    FROM channels c JOIN read_states r ON r.k = substr(c.k, -20) \
    WHERE c.k GLOB '00000000000000000000:*'";

pub struct Quiet {
    _hooks: Rc<Hooks>,
    _sound: Switch,
    _acks: Subscription,
    _own: [Interceptor; 2],
}

thread_local! {
    static CHATS: RefCell<Unread> = const { RefCell::new(Unread::new()) };
    static WAITING: Cell<bool> = const { Cell::new(false) };
}

pub fn held_back() {
    if !WAITING.replace(true) {
        defer(Hook::Read.into(), SETTLE_MS.into());
    }
}

pub fn hooks(incoming: Rc<Hooks>) -> Result<Quiet, String> {
    let sound = take(SOUND).map_err(|err| {
        format!(
            "this Discord version does not let one message be quiet ({})",
            err.name()
        )
    })?;
    let acks = subscribe(Hook::Read.into(), "MESSAGE_ACK@front", EVERY)
        .map_err(|_| "this Discord version does not say what you read".to_owned())?;
    let own = [(CHANNELS, Some(ACK)), (BULK, None)].map(|(prefix, suffix)| {
        observe(
            Hook::Read.into(),
            &Route {
                method: Some(Method::Post),
                endpoint: Endpoint::Path(Pattern {
                    prefix: prefix.to_owned(),
                    suffix: suffix.map(str::to_owned),
                }),
            },
        )
    });
    defer(Hook::Read.into(), 0);
    Ok(Quiet {
        _hooks: incoming,
        _sound: sound,
        _acks: acks,
        _own: own,
    })
}

pub fn settings() -> Vec<Spec> {
    let switch = |key: &str, title: &str, description: &str| Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Switch(SwitchSpec {
            default: false,
            holds: None,
        }),
    };
    vec![
        Spec {
            key: AFFECTED.to_owned(),
            title: "Where to ping once".to_owned(),
            description: None,
            kind: Kind::Select(Select {
                options: [
                    (BOTH, "People and groups"),
                    (PEOPLE, "Only people"),
                    (GROUPS, "Only groups"),
                ]
                .map(|(value, label)| Choice {
                    value: value.to_owned(),
                    label: label.to_owned(),
                })
                .to_vec(),
                default: BOTH.to_owned(),
            }),
        },
        switch(
            MENTIONS,
            "Always hear mentions",
            "A message that mentions you makes its sound anyway",
        ),
        switch(
            EVERYONE,
            "Always hear @everyone and @here",
            "In groups, they make their sound anyway",
        ),
        Spec {
            key: NEVER.to_owned(),
            title: "Always hear these people".to_owned(),
            description: Some("User IDs, separated by commas".to_owned()),
            kind: Kind::Text(String::new()),
        },
    ]
}

pub fn rule() -> OnePing {
    let text = |key| match setting(key) {
        Value::Text(text) => text,
        _ => String::new(),
    };
    let affected = text(AFFECTED);
    OnePing {
        people: affected != GROUPS,
        groups: affected != PEOPLE,
        mentions: gone::switch(MENTIONS),
        everyone: gone::switch(EVERYONE),
        never: ids(&text(NEVER)),
    }
}

pub fn arrived(channel: u64, message: u64) -> bool {
    CHATS.with_borrow_mut(|chats| chats.arrived(channel, message))
}

pub fn read(channel: u64, up_to: u64) {
    CHATS.with_borrow_mut(|chats| chats.read(channel, up_to));
}

pub fn told(payload: &Payload) {
    let json = payload.json();
    let id = |key: &str| json.get(key)?.unsigned();
    let (Some(channel), Some(message)) = (id("channel_id"), id("message_id")) else {
        return;
    };
    if json.get("manual").and_then(|flag| flag.boolean()) == Some(true) {
        CHATS.with_borrow_mut(|chats| chats.marked_unread(channel, message));
    } else {
        read(channel, message);
    }
}

fn read_in(path: &str) -> Option<(u64, u64)> {
    let path = path.split('?').next()?;
    let (channel, message) = path
        .strip_prefix(CHANNELS)?
        .strip_suffix(ACK)?
        .split_once(MESSAGES)?;
    Some((channel.parse().ok()?, message.parse().ok()?))
}

pub fn own_request(request: &Request, status: u16) {
    if !(200..300).contains(&status) {
        return;
    }
    if let Some((channel, message)) = read_in(&request.path) {
        read(channel, message);
    } else {
        held_back();
    }
}

pub fn forget() {
    CHATS.take();
}

pub async fn learn(wait: u64) {
    if let Ok(wait) = u32::try_from(wait)
        && wait > 0
    {
        sleep(wait).await;
        WAITING.set(false);
    }
    let Some(me) = current_user() else {
        return;
    };
    let found = match sql(UNREAD.to_owned(), Vec::new()).await {
        Ok(found) => found.rows,
        Err(err) => {
            write(Level::Info, &format!("one ping: nothing read ({err})"));
            return;
        }
    };
    if current_user() != Some(me) {
        return;
    }
    let number = |field: Option<&Field>| match field {
        Some(Field::Integer(number)) => u64::try_from(*number).ok(),
        _ => None,
    };
    CHATS.with_borrow_mut(|chats| {
        for row in &found {
            let Some(Field::Text(channel)) = row.first() else {
                continue;
            };
            let (Ok(channel), Some(read), Some(newest)) =
                (channel.parse(), number(row.get(1)), number(row.get(2)))
            else {
                continue;
            };
            chats.read(channel, read);
            if newest > read {
                chats.left_over([(channel, read)]);
            }
        }
    });
}
