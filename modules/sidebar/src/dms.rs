use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};

use plumecord_sdk::{AccountScope, Relationships, in_front, quoted, written_at};

use crate::json::{items, unsigned};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, defer, now, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{
    Action, Decorator, Glyph, GlyphArt, MenuTarget, Piece, Rendered, add_menu_action,
    current_place, decorate, toast,
};
use crate::words::Said;
use crate::{Hook, Toggle, fields, is_on, relationships, rows};

const ROW: &str = "dm-row";
const NO_ROW: &str = "the DM list was not found in this Discord version";
const WINS: &str = "peekWins";
const TIME: &str = "peekTime";
const WITHIN: &str = "unansweredWithin";
const HOUR_FIRST: &str = "hour";
const MESSAGE_FIRST: &str = "message";
const STATUS_FIRST: &str = "status";
const LINE: &str = "sunbird:line";
const SPARE_LINE: &str = "sunbird:spare-line";
const HIDDEN_WHILE_STREAMING: &str = "sunbird:username/";
const KEPT: &str = "plumecord:kept-messages";
const MOST: usize = 1_000;
const MOST_GONE: usize = 5_000;
const MOST_IDS: usize = 50;
const AT_ONCE: usize = 200;
const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const SETTLED_MS: u32 = 1_500;
const PERSON: u64 = 1;
const GROUP: u64 = 3;
const LIMITS: [(&str, &str, u64); 4] = [
    ("all", "All of them", u64::MAX),
    ("day", "From the last day", DAY),
    ("week", "From the last week", 7 * DAY),
    ("month", "From the last month", 30 * DAY),
];
const ROWS: [(Hook, &str); 2] = [
    (Hook::Leave, "Don't Mark as Unanswered"),
    (Hook::Mark, "Mark as Unanswered"),
];
const GHOST: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 4a7 7 0 0 0-7 7v8.62a.4.4 0 0 0 .594.35l.943-.523a4 4 0 0 1 3.927.023l.544.311a2 2 0 0 0 1.984 0l.544-.31a4 4 0 0 1 3.927-.024l.943.523a.4.4 0 0 0 .594-.35V11a7 7 0 0 0-7-7m-9 7a9 9 0 0 1 18 0v8.62c0 1.83-1.966 2.987-3.565 2.099l-.943-.524a2 2 0 0 0-1.964.012l-.543.31a4 4 0 0 1-3.97 0l-.543-.31a2 2 0 0 0-1.964-.012l-.942.524C4.966 22.607 3 21.45 3 19.62zm7.5-.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0M15 12a1.5 1.5 0 1 0 0-3a1.5 1.5 0 0 0 0 3"/></svg>"#;

const NEWEST: &str = "SELECT c.value, \
    (SELECT CAST(m.v AS TEXT) FROM messages m \
        WHERE m.k > printf('%020d:', c.value) AND m.k < printf('%020d;', c.value) \
        AND CAST(substr(m.k, 22) AS INTEGER) NOT IN (SELECT value FROM json_each(?)) \
        ORDER BY m.k DESC LIMIT 1), \
    (SELECT CAST(d.v AS TEXT) FROM channels d \
        WHERE d.k = '00000000000000000000:' || printf('%020d', c.value)), \
    (SELECT json_extract(CAST(r.v AS TEXT), '$.last_message_id') FROM read_states r \
        WHERE r.k = printf('%020d', c.value)) \
    FROM json_each(?) c";

const EVENTS: [(Hook, &str); 8] = [
    (Hook::Said, "MESSAGE_CREATE"),
    (Hook::Edited, "MESSAGE_UPDATE"),
    (Hook::Deleted, "MESSAGE_DELETE"),
    (Hook::Deleted, "MESSAGE_DELETE_BULK"),
    (Hook::Deleted, "MESSAGE_DELETE@dropped"),
    (Hook::Deleted, "MESSAGE_DELETE_BULK@dropped"),
    (Hook::Opened, "MESSAGE_ACK"),
    (Hook::SignedIn, "READY_SUPPLEMENTAL"),
];

#[derive(Default)]
struct Chat {
    kind: Option<u64>,
    person: Option<u64>,
    last: Option<Said>,
    ids: BTreeSet<u64>,
    loaded: bool,
    looked: Option<(String, bool)>,
    marked: bool,
}

impl Chat {
    fn note(&mut self, id: u64) {
        self.ids.insert(id);
        while self.ids.len() > MOST_IDS {
            self.ids.pop_first();
        }
    }

    fn said(&mut self, said: Said) {
        self.note(said.id);
        if self.last.as_ref().is_none_or(|last| last.id <= said.id) {
            self.last = Some(said);
        }
    }

    fn last(&self) -> Option<&Said> {
        let newest = self.ids.last().copied().unwrap_or_default();
        self.last.as_ref().filter(|last| last.id >= newest)
    }
}

#[derive(Default)]
struct Skipped {
    read: bool,
    people: BTreeSet<u64>,
}

thread_local! {
    static PEEK: RefCell<Option<Decorator>> = const { RefCell::new(None) };
    static MARKS: RefCell<Option<Decorator>> = const { RefCell::new(None) };
    static MENU: RefCell<Vec<(Action, Switch)>> = const { RefCell::new(Vec::new()) };
    static LISTENING: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
    static CHATS: RefCell<HashMap<u64, Chat>> = RefCell::default();
    static ASKED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static GONE: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
    static SKIPPED: RefCell<AccountScope<Skipped>> = const { RefCell::new(AccountScope::new()) };
    static KNOWN: RefCell<Relationships> = const { RefCell::new(Relationships::new()) };
    static TURN: Cell<u32> = const { Cell::new(0) };
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::select_from(
            WINS,
            "If they have a status",
            "What the line under the name shows then",
            &[
                (HOUR_FIRST, "The message for an hour, then the status"),
                (MESSAGE_FIRST, "The message"),
                (STATUS_FIRST, "The status"),
            ],
            HOUR_FIRST,
        ),
        fields::switch(
            TIME,
            "How long ago",
            "At the right end of the name, like 5m or 3h",
            true,
        ),
        fields::select_from(
            WITHIN,
            "Which unanswered DMs",
            "",
            &LIMITS.map(|(id, title, _)| (id, title)),
            LIMITS[0].0,
        ),
    ]
}

pub fn row() -> Result<(), String> {
    decorate(Hook::Peek.into(), ROW, 0)
        .map(drop)
        .map_err(|_| NO_ROW.to_owned())
}

pub fn sync() {
    let (peek, marks) = (is_on(Toggle::MessagePeek), is_on(Toggle::Ghosted));
    if !peek && !marks {
        stop();
        return;
    }
    if LISTENING.with_borrow(Vec::is_empty) {
        start();
    }
    hold(&PEEK, peek, Hook::Peek, 2);
    hold(&MARKS, marks, Hook::Unanswered, 1);
    if !marks {
        MENU.take();
    } else if MENU.with_borrow(Vec::is_empty) {
        MENU.set(menu());
    }
    redraw(None);
}

fn hold(
    held: &'static std::thread::LocalKey<RefCell<Option<Decorator>>>,
    wanted: bool,
    hook: Hook,
    priority: i32,
) {
    if !wanted {
        held.take();
    } else if held.with_borrow(Option::is_none) {
        held.set(decorate(hook.into(), ROW, priority).ok());
    }
}

fn start() {
    let mut held = EVENTS
        .iter()
        .filter_map(|&(hook, event)| {
            subscribe(hook.into(), &in_front(event), Filter::default())
                .inspect_err(|err| {
                    write(Level::Warn, &format!("dms: no {event} ({})", err.name()));
                })
                .ok()
        })
        .collect::<Vec<_>>();
    held.extend(relationships::follow(Hook::Blocked.into()).unwrap_or_default());
    LISTENING.set(held);
    let kept = storage::get(KEPT)
        .and_then(|kept| Json::parse(&kept))
        .map_or_default(|kept| kept.items());
    leave_out(
        kept.iter()
            .filter(|row| unsigned(row, "guild").is_none())
            .filter_map(|row| unsigned(row, "id")),
    );
    let turn = TURN.get().wrapping_add(1);
    TURN.set(turn);
    defer(Hook::Minute.into(), turn.into());
}

fn leave_out(ids: impl IntoIterator<Item = u64>) {
    GONE.with_borrow_mut(|gone| {
        gone.extend(ids);
        while gone.len() > MOST_GONE {
            gone.pop_first();
        }
    });
}

fn stop() {
    TURN.set(TURN.get().wrapping_add(1));
    PEEK.take();
    MARKS.take();
    MENU.take();
    LISTENING.take();
    GONE.take();
    KNOWN.set(Relationships::new());
    forget();
}

fn forget() {
    CHATS.take();
    ASKED.take();
}

pub fn switched() {
    forget();
    redraw(None);
}

fn redraw(chat: Option<u64>) {
    for held in [&PEEK, &MARKS] {
        held.with_borrow(|held| {
            if let Some(held) = held {
                held.invalidate(chat);
            }
        });
    }
}

fn menu() -> Vec<(Action, Switch)> {
    let rows = ROWS
        .iter()
        .map(|&(hook, label)| {
            let place = take(&format!(
                "place-row-{}-before-close-dm-only",
                u32::from(hook)
            ))
            .ok()?;
            let row = rows::row(label, None);
            let row = add_menu_action(hook.into(), MenuTarget::User, &row).ok()?;
            Some((row, place))
        })
        .collect::<Option<Vec<_>>>();
    rows.unwrap_or_else(|| {
        write(Level::Info, "dms: no row in the menu of a DM");
        Vec::new()
    })
}

fn key(user: u64) -> String {
    format!("answeredAnyway:{user}")
}

fn skipped<R>(work: impl FnOnce(u64, &mut Skipped) -> R) -> Option<R> {
    SKIPPED.with_borrow_mut(|scope| {
        scope.with_front(current_user(), |user, skipped| {
            if !skipped.read {
                skipped.read = true;
                skipped.people = storage::get(&key(user))
                    .and_then(|text| Json::parse(&text)?.text())
                    .map_or_default(|text| {
                        text.split(',').filter_map(|id| id.parse().ok()).collect()
                    });
            }
            work(user, skipped)
        })
    })
}

pub fn row_shown(hook: Hook, person: u64) -> bool {
    let skips = skipped(|_, skipped| skipped.people.contains(&person)) == Some(true);
    match hook {
        Hook::Leave => !skips,
        Hook::Mark => skips,
        _ => false,
    }
}

pub fn skip(person: u64, skips: bool) {
    let saved = skipped(|user, skipped| {
        let changed = if skips {
            skipped.people.insert(person)
        } else {
            skipped.people.remove(&person)
        };
        let people = skipped
            .people
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        if !changed {
            return true;
        }
        if people.is_empty() {
            storage::delete(&key(user));
            return true;
        }
        storage::set(&key(user), &quoted(&people)).is_ok()
    });
    if saved == Some(false) {
        write(Level::Warn, "dms: the people left out were not saved");
        toast("Couldn't save that");
    }
    let chats = CHATS.with_borrow(|chats| {
        chats
            .iter()
            .filter(|(_, chat)| chat.person == Some(person))
            .map(|(&id, _)| id)
            .collect::<Vec<_>>()
    });
    for chat in chats {
        redraw(Some(chat));
    }
}

fn knows(me: Option<u64>) -> bool {
    KNOWN.with_borrow(|known| known.knows(me))
}

fn blocked(person: u64) -> bool {
    KNOWN.with_borrow(|known| {
        known
            .get(person)
            .is_some_and(|person| person.blocked() || person.ignored)
    })
}

fn ago(id: u64) -> u64 {
    now().saturating_sub(written_at(id))
}

fn label(ago: u64) -> String {
    let days = ago / DAY;
    match (days, ago / HOUR) {
        (365.., _) => format!("{}y", days / 365),
        (30.., _) => format!("{}mo", days / 30),
        (1.., _) => format!("{days}d"),
        (_, hours @ 1..) => format!("{hours}h"),
        _ => format!("{}m", (ago / MINUTE).max(1)),
    }
}

fn spare(ago: u64) -> bool {
    match fields::text_of(WINS).as_str() {
        MESSAGE_FIRST => false,
        STATUS_FIRST => true,
        _ => ago >= HOUR,
    }
}

fn limit() -> u64 {
    let picked = fields::text_of(WITHIN);
    LIMITS
        .iter()
        .find(|(id, ..)| *id == picked)
        .map_or(u64::MAX, |&(.., within)| within)
}

fn mark(uri: &str) -> Glyph {
    Glyph {
        art: GlyphArt::Svg(String::new()),
        color: None,
        uri: Some(uri.to_owned()),
    }
}

const fn piece(text: String, icons: Vec<Glyph>) -> Piece {
    Piece {
        text,
        color: None,
        icons,
    }
}

pub fn render(tag: Hook, id: u64) -> Option<Rendered> {
    let me = current_user()?;
    let ask = CHATS.with_borrow_mut(|chats| {
        if chats.len() >= MOST && !chats.contains_key(&id) {
            chats.clear();
        }
        !chats.entry(id).or_default().loaded
    });
    let known = knows(Some(me));
    if ask || !known {
        look_up(id);
    }
    if !known {
        return None;
    }
    let pieces = CHATS.with_borrow_mut(|chats| {
        let chat = chats.get_mut(&id)?;
        if tag == Hook::Unanswered {
            chat.marked = unanswered(chat, me);
            return chat.marked.then(|| {
                let ghost = Glyph {
                    art: GlyphArt::Svg(GHOST.to_owned()),
                    color: None,
                    uri: None,
                };
                vec![piece("Unanswered".to_owned(), vec![ghost])]
            });
        }
        let said = chat.last()?;
        let ago = ago(said.id);
        let line = said.line(me, chat.kind == Some(GROUP), blocked(said.author));
        let (label, spare) = (label(ago), spare(ago));
        chat.looked = Some((label.clone(), spare));
        let place = if spare { SPARE_LINE } else { LINE };
        let mut pieces = vec![piece(line, vec![mark(place), mark(HIDDEN_WHILE_STREAMING)])];
        if fields::is_on(TIME) {
            pieces.push(piece(label, Vec::new()));
        }
        Some(pieces)
    })?;
    Some(Rendered { pieces, tint: None })
}

fn unanswered(chat: &Chat, me: u64) -> bool {
    let Some(said) = chat.last() else {
        return false;
    };
    chat.kind == Some(PERSON)
        && said.author != me
        && said.written
        && !said.bot
        && !blocked(said.author)
        && ago(said.id) <= limit()
        && skipped(|_, skipped| skipped.people.contains(&said.author)) == Some(false)
}

fn look_up(chat: u64) {
    let first = ASKED.with_borrow_mut(|asked| {
        let first = asked.is_empty();
        if !asked.contains(&chat) {
            asked.push(chat);
        }
        first
    });
    if first {
        defer(Hook::LookUp.into(), 0);
    }
}

fn number(field: Option<&Field>) -> Option<u64> {
    match field? {
        Field::Integer(number) => u64::try_from(*number).ok(),
        Field::Text(text) => text.parse().ok(),
        _ => None,
    }
}

fn parsed(field: Option<&Field>) -> Option<Json> {
    match field? {
        Field::Text(text) => Json::parse(text),
        _ => None,
    }
}

fn list(ids: impl IntoIterator<Item = u64>) -> String {
    let ids = ids.into_iter().map(|id| id.to_string()).collect::<Vec<_>>();
    format!("[{}]", ids.join(","))
}

pub async fn load() {
    if LISTENING.with_borrow(Vec::is_empty) {
        return;
    }
    let me = current_user();
    if !knows(me) {
        let loaded = relationships::load(&KNOWN).await;
        if current_user() != me {
            ASKED.take();
            return;
        }
        if let Err(err) = loaded {
            write(Level::Warn, &format!("dms: {err}"));
            ASKED.take();
            return;
        }
        redraw(None);
    }
    let asked = ASKED.with_borrow_mut(|asked| {
        let some = asked.len().min(AT_ONCE);
        asked.drain(..some).collect::<Vec<_>>()
    });
    let (Some(me), false) = (me, asked.is_empty()) else {
        return;
    };
    let gone = GONE.with_borrow(|gone| list(gone.iter().copied()));
    let found = sql(NEWEST.to_owned(), vec![gone, list(asked.iter().copied())])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("dms: {err}")));
    if current_user() != Some(me) {
        return;
    }
    let mut changed = Vec::new();
    CHATS.with_borrow_mut(|chats| {
        GONE.with_borrow(|gone| {
            for id in &asked {
                chats.entry(*id).or_default().loaded = true;
            }
            for row in found.map_or_default(|found| found.rows) {
                let Some(id) = number(row.first()) else {
                    continue;
                };
                let chat = chats.entry(id).or_default();
                let channel = parsed(row.get(2));
                if let Some(channel) = &channel {
                    chat.kind = unsigned(channel, "type");
                    chat.person = channel
                        .get("recipient_ids")
                        .and_then(|people| people.items().first()?.unsigned())
                        .filter(|_| chat.kind == Some(PERSON));
                }
                let newest = channel
                    .as_ref()
                    .and_then(|channel| unsigned(channel, "last_message_id"));
                for id in [newest, number(row.get(3))].into_iter().flatten() {
                    if !gone.contains(&id) {
                        chat.note(id);
                    }
                }
                if let Some(message) = parsed(row.get(1))
                    && let Some(id) = unsigned(&message, "id").filter(|id| !gone.contains(id))
                {
                    match Said::of(&message, me) {
                        Some(said) => chat.said(said),
                        None => chat.note(id),
                    }
                }
                if chat.last().is_some() {
                    changed.push(id);
                }
            }
        });
    });
    for chat in changed {
        redraw(Some(chat));
    }
    if ASKED.with_borrow(|asked| !asked.is_empty()) {
        defer(Hook::LookUp.into(), 0);
    }
}

fn again(chat: u64) {
    let known = CHATS.with_borrow_mut(|chats| {
        chats
            .get_mut(&chat)
            .is_some_and(|chat| std::mem::replace(&mut chat.loaded, false))
    });
    if known {
        look_up(chat);
    }
}

fn unresolved(chat: u64) -> bool {
    CHATS.with_borrow(|chats| {
        chats
            .get(&chat)
            .is_some_and(|chat| chat.loaded && chat.last().is_none())
    })
}

pub async fn heard(tag: Hook, payload: &Payload) {
    if tag == Hook::Blocked {
        relationships::take(&KNOWN, payload);
        redraw(None);
        if relationships::settle(&KNOWN).await.is_ok() {
            redraw(None);
        }
        return;
    }
    if tag == Hook::SignedIn {
        sleep(SETTLED_MS).await;
        switched();
        return;
    }
    if payload.guild().is_some() {
        return;
    }
    let Some(chat) = payload.channel() else {
        return;
    };
    match tag {
        Hook::Said | Hook::Edited => written(tag, chat, &payload.json()),
        Hook::Deleted => deleted(chat, &payload.json()),
        Hook::Opened if unresolved(chat) => {
            sleep(SETTLED_MS).await;
            again(chat);
        }
        _ => {}
    }
}

fn written(tag: Hook, chat: u64, message: &Json) {
    let (Some(me), Some(id)) = (current_user(), unsigned(message, "id")) else {
        return;
    };
    let said = Said::of(message, me);
    let changed = CHATS.with_borrow_mut(|chats| {
        if chats.len() >= MOST && !chats.contains_key(&chat) {
            chats.clear();
        }
        if tag == Hook::Edited {
            let Some(chat) = chats.get_mut(&chat) else {
                return false;
            };
            let last = chat.last.as_ref().is_some_and(|last| last.id == id);
            let edited = message.get("content").is_some();
            if let Some(said) = said.filter(|_| last && edited) {
                chat.last = Some(said);
                return true;
            }
            return false;
        }
        let chat = chats.entry(chat).or_default();
        match said {
            Some(said) => chat.said(said),
            None => chat.note(id),
        }
        true
    });
    if changed {
        redraw(Some(chat));
    }
}

fn deleted(chat: u64, event: &Json) {
    let mut ids = items(event, "ids")
        .iter()
        .filter_map(Json::unsigned)
        .collect::<HashSet<_>>();
    ids.extend(unsigned(event, "id"));
    leave_out(ids.iter().copied());
    let newest = CHATS.with_borrow_mut(|chats| {
        let Some(chat) = chats.get_mut(&chat) else {
            return false;
        };
        let newest = chat.ids.last().is_some_and(|id| ids.contains(id));
        chat.ids.retain(|id| !ids.contains(id));
        chat.last.take_if(|last| newest || ids.contains(&last.id));
        newest
    });
    if newest {
        redraw(Some(chat));
        again(chat);
    }
}

pub async fn minute(turn: u64) {
    let turns = || u64::from(TURN.get()) == turn;
    while turns() {
        let left = MINUTE - now() % MINUTE;
        sleep(u32::try_from(left).unwrap_or_default().saturating_add(50)).await;
        if !turns() {
            return;
        }
        if !knows(current_user()) {
            redraw(None);
            continue;
        }
        let limit = limit();
        let changed = CHATS.with_borrow(|chats| {
            chats
                .iter()
                .filter(|(_, chat)| {
                    chat.last().is_some_and(|said| {
                        let ago = ago(said.id);
                        chat.marked && ago > limit
                            || chat.looked.as_ref().is_some_and(|(before, was)| {
                                *before != label(ago) || *was != spare(ago)
                            })
                    })
                })
                .map(|(&id, _)| id)
                .collect::<Vec<_>>()
        });
        for chat in changed {
            redraw(Some(chat));
        }
        if let Some(open) = current_place().channel.filter(|open| unresolved(*open)) {
            again(open);
        }
    }
}
