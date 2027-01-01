use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use plumecord_sdk::{Relationships, in_front};

use crate::json::{items, unsigned};
use crate::sunbird::plugin::discord::{
    Endpoint, Interceptor, Method, Pattern, Request, Route, observe,
};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, defer, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Decorator, Glyph, GlyphArt, Piece, Rendered, decorate};
use crate::tally::Tally;
use crate::{Hook, fields, relationships};

const SWITCH: &str = "unread-counts";
const PLACE: &str = "channel-end";
const LAST: i32 = 100;
const MUTED: &str = "countMuted";
const SHORT: &str = "countShort";
const SHORTENED: usize = 99;
const MOST: usize = 999;
const PILL: &str = "sunbird:unread";
const PILL_MUTED: &str = "sunbird:unread-muted";
const NOT_FOUND: &str = "The unread channels were not found in this Discord version";
const GATHER_MS: u32 = 300;
const SETTLE_MS: u32 = 3_000;
const EPHEMERAL: u64 = 1 << 6;
const CHANNELS: &str = "/channels/";
const MESSAGES: &str = "/messages/";
const ACK: &str = "/ack";
const BULK: &str = "/read-states/ack-bulk";

const EVENTS: [(Hook, &str); 11] = [
    (Hook::CountSaid, "MESSAGE_CREATE"),
    (Hook::CountDeleted, "MESSAGE_DELETE"),
    (Hook::CountDeleted, "MESSAGE_DELETE_BULK"),
    (Hook::CountDeleted, "MESSAGE_DELETE@dropped"),
    (Hook::CountDeleted, "MESSAGE_DELETE_BULK@dropped"),
    (Hook::CountRead, "MESSAGE_ACK"),
    (Hook::CountNewest, "PASSIVE_UPDATE_V1"),
    (Hook::CountNewest, "PASSIVE_UPDATE_V2"),
    (Hook::CountNewest, "CHANNEL_UNREAD_UPDATE"),
    (Hook::CountNewest, "THREAD_LIST_SYNC"),
    (Hook::CountReady, "READY_SUPPLEMENTAL"),
];
const LISTS: [&str; 4] = [
    "channels",
    "updated_channels",
    "channel_unread_updates",
    "threads",
];

const KNOWN_SO_FAR: &str = "SELECT substr(c.k, -20), \
    CAST(json_extract(CAST(r.v AS TEXT), '$.ack_message_id') AS INTEGER), \
    max(coalesce(CAST(json_extract(CAST(r.v AS TEXT), '$.last_message_id') AS INTEGER), 0), \
        coalesce(CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS INTEGER), 0)) \
        AS newest \
    FROM channels c JOIN read_states r ON r.k = substr(c.k, -20) \
    ORDER BY newest DESC LIMIT 9000";

pub struct Counts {
    _switch: Switch,
    row: Decorator,
    _events: Vec<Subscription>,
    _own: [Interceptor; 2],
}

thread_local! {
    static TALLY: RefCell<Tally> = RefCell::default();
    static CHANGED: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
    static PEOPLE: RefCell<Relationships> = const { RefCell::new(Relationships::new()) };
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

pub fn settings() -> [Spec; 2] {
    [
        fields::switch(
            MUTED,
            "Muted channels too",
            "Unread counts on channels, categories and servers you muted",
            false,
        ),
        fields::switch(SHORT, "Stop at 99", "Shows 99+ from there on", false),
    ]
}

pub fn hooks() -> Result<Counts, String> {
    let missing = || NOT_FOUND.to_owned();
    let switch = take(SWITCH).map_err(|_| missing())?;
    let row = decorate(Hook::Count.into(), PLACE, LAST).map_err(|_| missing())?;
    let mut events = Vec::new();
    for (hook, event) in EVENTS {
        match subscribe(hook.into(), &in_front(event), Filter::default()) {
            Ok(held) => events.push(held),
            Err(err) if matches!(hook, Hook::CountSaid | Hook::CountRead) => {
                write(Level::Warn, &format!("counts: no {event} ({})", err.name()));
                return Err(missing());
            }
            Err(err) => write(Level::Info, &format!("counts: no {event} ({})", err.name())),
        }
    }
    events.extend(relationships::follow(Hook::CountPeople.into()).unwrap_or_default());
    let own = [(CHANNELS, Some(ACK)), (BULK, None)].map(|(prefix, suffix)| {
        observe(
            Hook::CountRead.into(),
            &Route {
                method: Some(Method::Post),
                endpoint: Endpoint::Path(Pattern {
                    prefix: prefix.to_owned(),
                    suffix: suffix.map(str::to_owned),
                }),
            },
        )
    });
    learn_in(0);
    Ok(Counts {
        _switch: switch,
        row,
        _events: events,
        _own: own,
    })
}

impl Counts {
    pub fn redraw(&self) {
        self.row.invalidate(None);
    }

    pub fn redraw_changed(&self) {
        for channel in CHANGED.take() {
            self.row.invalidate(Some(channel));
        }
    }
}

pub fn forget() {
    TALLY.take();
    CHANGED.take();
    PEOPLE.set(Relationships::new());
    ASKED.set(ASKED.get() + 1);
}

fn learn_in(wait: u32) {
    let turn = ASKED.get() + 1;
    ASKED.set(turn);
    defer(Hook::CountReady.into(), turn << 1 | u64::from(wait > 0));
}

pub fn switched() {
    forget();
    learn_in(0);
}

fn changed(channel: u64) {
    let first = CHANGED.with_borrow_mut(|changed| {
        let first = changed.is_empty();
        changed.insert(channel);
        first
    });
    if first {
        defer(Hook::Count.into(), 0);
    }
}

pub async fn gather() {
    sleep(GATHER_MS).await;
}

pub async fn learn(asked: u64) -> bool {
    let (turn, waits) = (asked >> 1, asked & 1 == 1);
    if waits {
        sleep(SETTLE_MS).await;
    }
    let Some(me) = current_user().filter(|_| ASKED.get() == turn) else {
        return false;
    };
    if !PEOPLE.with_borrow(|people| people.knows(Some(me)))
        && let Err(err) = relationships::load(&PEOPLE).await
    {
        write(Level::Info, &format!("counts: {err}"));
    }
    let found = match sql(KNOWN_SO_FAR.to_owned(), Vec::new()).await {
        Ok(found) => found.rows,
        Err(err) => {
            write(Level::Info, &format!("counts: nothing read ({err})"));
            return false;
        }
    };
    if current_user() != Some(me) || ASKED.get() != turn {
        return false;
    }
    let number = |field: Option<&Field>| match field {
        Some(Field::Integer(number)) => u64::try_from(*number).ok(),
        _ => None,
    };
    TALLY.with_borrow_mut(|tally| {
        for row in &found {
            let Some(Field::Text(channel)) = row.first() else {
                continue;
            };
            if let (Ok(channel), Some(read), Some(newest)) =
                (channel.parse(), number(row.get(1)), number(row.get(2)))
            {
                tally.told(channel, read, newest);
            }
        }
    });
    true
}

fn left_out(person: u64) -> bool {
    PEOPLE.with_borrow(|people| {
        people
            .get(person)
            .is_some_and(|person| person.blocked() || person.ignored)
    })
}

pub fn heard(tag: Hook, payload: &Payload) {
    match tag {
        Hook::CountReady => {
            TALLY.with_borrow_mut(Tally::signed_in_again);
            return learn_in(SETTLE_MS);
        }
        Hook::CountPeople => return relationships::take(&PEOPLE, payload),
        _ => {}
    }
    let json = payload.json();
    if tag == Hook::CountNewest {
        TALLY.with_borrow_mut(|tally| {
            for channel in LISTS.iter().flat_map(|list| items(&json, list)) {
                if let (Some(id), Some(newest)) = (
                    unsigned(&channel, "id"),
                    unsigned(&channel, "last_message_id"),
                ) {
                    tally.newest_is(id, newest);
                    changed(id);
                }
            }
        });
        return;
    }
    let Some(channel) = payload.channel().or_else(|| unsigned(&json, "channel_id")) else {
        return;
    };
    let moved = TALLY.with_borrow_mut(|tally| match tag {
        Hook::CountSaid => {
            let Some(id) = unsigned(&json, "id") else {
                return false;
            };
            let author = json
                .get("author")
                .and_then(|author| unsigned(&author, "id"));
            let mine = author.is_some() && author == current_user();
            let only_here = unsigned(&json, "flags").unwrap_or_default() & EPHEMERAL != 0;
            let counts = !mine && !only_here && !author.is_some_and(left_out);
            tally.arrived(channel, id, counts);
            if mine {
                tally.read_further(channel, id);
            }
            true
        }
        Hook::CountDeleted => {
            let mut ids = items(&json, "ids")
                .iter()
                .filter_map(Json::unsigned)
                .collect::<Vec<_>>();
            ids.extend(unsigned(&json, "id"));
            ids.into_iter()
                .filter(|&id| tally.deleted(channel, id))
                .count()
                > 0
        }
        Hook::CountRead => {
            let Some(message) = unsigned(&json, "message_id") else {
                return false;
            };
            if json.get("manual").and_then(|manual| manual.boolean()) == Some(true) {
                tally.read(channel, message);
            } else {
                tally.read_further(channel, message);
            }
            true
        }
        _ => false,
    });
    if moved {
        changed(channel);
    }
}

fn read_in(path: &str) -> Option<(u64, u64)> {
    let (channel, message) = path
        .split('?')
        .next()?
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
        TALLY.with_borrow_mut(|tally| tally.read(channel, message));
        changed(channel);
    } else {
        learn_in(SETTLE_MS);
    }
}

pub fn render(channel: u64) -> Option<Rendered> {
    let most = if fields::is_on(SHORT) {
        SHORTENED
    } else {
        MOST
    };
    let text = TALLY.with_borrow(|tally| tally.label(channel, most))?;
    let uri = if fields::is_on(MUTED) {
        PILL_MUTED
    } else {
        PILL
    };
    let pill = Glyph {
        art: GlyphArt::Svg(String::new()),
        color: None,
        uri: Some(uri.to_owned()),
    };
    let piece = Piece {
        text,
        color: None,
        icons: vec![pill],
    };
    Some(Rendered {
        pieces: vec![piece],
        tint: None,
    })
}
