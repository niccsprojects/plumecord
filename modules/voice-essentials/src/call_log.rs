use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use plumecord_sdk::{Relationship, Relationships, Unavailable, in_front};
use sunbird_sdk::Slot;

use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, now, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, ButtonStyle, MenuTarget, Mounted, Node, Panel, UserPanel, add_user_panel, mount,
};
use crate::{Hook, call_window, fields, parts, relationships, rows};

pub const TITLE: &str = "Call log";
pub const BUTTON: &str = "callLogButton";
pub const FRIENDS: &str = "callLogFriends";
const CHANGED: &str = "VOICE_STATE_UPDATE";
const READY: &str = "READY";
const MOST: usize = 200;
const SETTLE_MS: u32 = 5000;
const LINE_MS: u32 = 8000;
const FRIEND: u64 = 1;
const LIST: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 5h3v3H4zm5 .4h11v2.2H9zM4 10.5h3v3H4zm5 .4h11v2.2H9zM4 16h3v3H4zm5 .4h11v2.2H9z"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum What {
    Entered(u64),
    Joined,
    Left,
    Moved(u64),
    Streams(bool),
    Camera(bool),
}

#[derive(Clone)]
pub struct Entry {
    pub number: u64,
    pub at: u64,
    pub user: u64,
    pub own: bool,
    pub name: Option<String>,
    pub face: Option<String>,
    pub what: What,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Shares {
    streams: bool,
    camera: bool,
}

struct Call {
    guild: Option<u64>,
    channel: u64,
    people: HashMap<u64, Shares>,
}

#[derive(Default)]
struct Log {
    call: Option<Call>,
    entries: VecDeque<Entry>,
    last: u64,
}

struct Seen {
    user: u64,
    guild: Option<u64>,
    channel: Option<u64>,
    shares: Shares,
    name: Option<String>,
    face: Option<String>,
}

pub struct Hooks {
    _events: Vec<Subscription>,
    _row: Option<Action>,
}

struct Line {
    panel: UserPanel,
    _switch: Switch,
}

thread_local! {
    static LOG: RefCell<Log> = RefCell::default();
    static PEOPLE: RefCell<Relationships> = const { RefCell::new(Relationships::new()) };
    static SHORTCUT: RefCell<Option<Mounted>> = const { RefCell::new(None) };
    static LINE: RefCell<Option<Line>> = const { RefCell::new(None) };
    static LINES: Cell<u64> = const { Cell::new(0) };
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::switch(
            BUTTON,
            "Button beside Mute",
            "Only while you're in a call. The row in the channel's menu stays",
            true,
        ),
        fields::switch(
            FRIENDS,
            "Show when a friend joins",
            "A line in the voice panel for a few seconds, without a sound",
            false,
        ),
    ]
}

pub fn hooks() -> Result<Hooks, Unavailable> {
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let changed = subscribe(Hook::Voice.into(), &in_front(CHANGED), all)
        .map_err(|err| Unavailable(format!("Discord's voice events don't arrive ({err:?})")))?;
    let mut events = vec![changed];
    events.extend(subscribe(Hook::Ready.into(), READY, all));
    events.extend(
        relationships::follow(Hook::People.into())
            .inspect_err(|err| write(Level::Warn, &format!("no news of blocked people ({err:?})")))
            .unwrap_or_default(),
    );
    let row = rows::menu(Hook::OpenLog, MenuTarget::Channel, TITLE, "ClipboardList")
        .inspect_err(|Unavailable(why)| write(Level::Info, why))
        .ok();
    start();
    Ok(Hooks {
        _events: events,
        _row: row,
    })
}

impl Drop for Hooks {
    fn drop(&mut self) {
        forget();
    }
}

pub fn start() {
    LOG.with_borrow_mut(|log| log.call = own_call());
    adopt();
}

pub fn forget() {
    call_window::close();
    SHORTCUT.set(None);
    LINE.set(None);
    LOG.take();
    PEOPLE.take();
}

pub async fn know_people() {
    if PEOPLE.with_borrow(|people| people.knows(current_user())) {
        return;
    }
    match relationships::load(&PEOPLE).await {
        Ok(()) => call_window::refresh().await,
        Err(err) => write(
            Level::Info,
            &format!("only your own lines until blocked people are known ({err})"),
        ),
    }
}

pub async fn person(payload: &Payload) {
    relationships::take(&PEOPLE, payload);
    if let Err(err) = relationships::settle(&PEOPLE).await {
        write(
            Level::Info,
            &format!("blocked people weren't read again ({err})"),
        );
    }
    if !crate::is_on(crate::Toggle::VoiceChannelLog) {
        PEOPLE.take();
    }
}

fn told(user: u64, wanted: impl Fn(Option<&Relationship>) -> bool) -> bool {
    PEOPLE.with_borrow(|people| {
        let person = people.get(user);
        people.knows(current_user())
            && !person.is_some_and(|person| person.blocked() || person.ignored)
            && wanted(person)
    })
}

pub fn adopt() {
    show_button();
    if !fields::is_on(FRIENDS) {
        LINE.set(None);
    }
}

pub fn after(number: u64) -> Vec<Entry> {
    LOG.with_borrow(|log| {
        log.entries
            .iter()
            .filter(|entry| entry.number > number)
            .filter(|entry| entry.own || told(entry.user, |_| true))
            .cloned()
            .collect()
    })
}

pub fn in_channel(channel: u64) -> bool {
    LOG.with_borrow(|log| {
        log.call
            .as_ref()
            .is_some_and(|call| call.channel == channel)
    })
}

fn show_button() {
    let wanted = fields::is_on(BUTTON) && LOG.with_borrow(|log| log.call.is_some());
    if wanted == SHORTCUT.with_borrow(Option::is_some) {
        return;
    }
    SHORTCUT.set(wanted.then(button).flatten());
}

fn button() -> Option<Mounted> {
    let icon = Icon::Svg(LIST.to_owned());
    let look = parts::glyph(TITLE, icon, ButtonStyle::Icon);
    let node = Node::create(Hook::OpenLog.into(), &look).ok()?;
    mount(Slot::AccountActions.name(), &node)
        .inspect_err(|err| write(Level::Info, &format!("no call log button ({err:?})")))
        .ok()
}

fn flag(json: &Json, key: &str) -> bool {
    json.get(key).and_then(|flag| flag.boolean()) == Some(true)
}

fn id(json: &Json, key: &str) -> Option<u64> {
    json.get(key)?.unsigned()
}

fn stored(key: &str) -> Option<Json> {
    Json::parse(&storage::get(key)?)
}

fn state_here() -> Option<Json> {
    stored(&format!("sunbird:voice-state:{}", current_user()?)).filter(|state| flag(state, "here"))
}

fn own_call() -> Option<Call> {
    let state = state_here()?;
    let channel = id(&state, "channel_id")?;
    Some(Call {
        guild: id(&state, "guild_id"),
        channel,
        people: there(channel),
    })
}

fn there(channel: u64) -> HashMap<u64, Shares> {
    let Some(people) = stored(&format!("sunbird:voice-room:{channel}")) else {
        return HashMap::new();
    };
    people
        .items()
        .iter()
        .filter_map(Json::unsigned)
        .map(|user| {
            let shares =
                stored(&format!("sunbird:voice-state:{user}")).map_or_default(|state| Shares {
                    streams: flag(&state, "streams"),
                    camera: flag(&state, "camera"),
                });
            (user, shares)
        })
        .collect()
}

fn seen(json: &Json) -> Option<Seen> {
    let member = json.get("member");
    let person = member.as_ref().and_then(|member| member.get("user"));
    let text = |from: Option<&Json>, key: &str| {
        from?
            .get(key)?
            .text()
            .filter(|text| !text.trim().is_empty())
    };
    Some(Seen {
        user: id(json, "user_id")?,
        guild: id(json, "guild_id"),
        channel: id(json, "channel_id"),
        shares: Shares {
            streams: flag(json, "self_stream"),
            camera: flag(json, "self_video"),
        },
        name: text(member.as_ref(), "nick")
            .or_else(|| text(person.as_ref(), "global_name"))
            .or_else(|| text(person.as_ref(), "username")),
        face: text(person.as_ref(), "avatar"),
    })
}

impl Log {
    fn add(&mut self, seen: &Seen, own: bool, what: What) {
        self.last += 1;
        self.entries.push_back(Entry {
            number: self.last,
            at: now(),
            user: seen.user,
            own,
            name: seen.name.clone(),
            face: seen.face.clone(),
            what,
        });
        while self.entries.len() > MOST {
            self.entries.pop_front();
        }
    }

    fn follow(&mut self, seen: &Seen, own: bool) -> bool {
        let Some(call) = &mut self.call else {
            if let Some(channel) = seen.channel.filter(|_| own) {
                self.enter(seen, channel);
            }
            return false;
        };
        if seen.channel == Some(call.channel) {
            let before = call.people.insert(seen.user, seen.shares);
            let Some(before) = before else {
                self.add(seen, own, What::Joined);
                return !own;
            };
            if before.streams != seen.shares.streams {
                self.add(seen, own, What::Streams(seen.shares.streams));
            }
            if before.camera != seen.shares.camera {
                self.add(seen, own, What::Camera(seen.shares.camera));
            }
            return false;
        }
        if seen.channel.is_none() && seen.guild != call.guild {
            return false;
        }
        if own {
            if let Some(channel) = seen.channel {
                self.enter(seen, channel);
            } else {
                self.leave(seen);
            }
        } else if call.people.remove(&seen.user).is_some() {
            self.add(seen, own, seen.channel.map_or(What::Left, What::Moved));
        }
        false
    }

    fn channel(&self) -> Option<u64> {
        self.call.as_ref().map(|call| call.channel)
    }

    fn leave(&mut self, seen: &Seen) {
        if self.call.take().is_some() {
            self.add(seen, true, What::Left);
        }
    }

    fn enter(&mut self, seen: &Seen, channel: u64) {
        let mut people = there(channel);
        people.insert(seen.user, seen.shares);
        self.call = Some(Call {
            guild: seen.guild,
            channel,
            people,
        });
        self.add(seen, true, What::Entered(channel));
    }
}

pub async fn event(tag: Hook, payload: &Payload) {
    if tag == Hook::Ready {
        sleep(SETTLE_MS).await;
        if crate::is_on(crate::Toggle::VoiceChannelLog) {
            start();
            know_people().await;
        }
        return;
    }
    let (Some(seen), Some(me)) = (seen(&payload.json()), current_user()) else {
        return;
    };
    let own = seen.user == me;
    let elsewhere = own && seen.channel.is_some() && state_here().is_none();
    let (joined, moved) = LOG.with_borrow_mut(|log| {
        let before = log.channel();
        let joined = if elsewhere {
            log.leave(&seen);
            false
        } else {
            log.follow(&seen, own)
        };
        (joined, log.channel() != before)
    });
    if own {
        show_button();
    }
    if moved {
        hush();
    }
    call_window::refresh().await;
    if joined {
        greet(&seen).await;
    }
}

fn hush() {
    LINES.set(LINES.get() + 1);
    say(None);
}

fn greets(seen: &Seen) -> bool {
    let friend = |person: Option<&Relationship>| person.is_some_and(|one| one.kind == FRIEND);
    let together = LOG.with_borrow(|log| {
        log.call.as_ref().is_some_and(|call| {
            Some(call.channel) == seen.channel && call.people.contains_key(&seen.user)
        })
    });
    together && fields::is_on(FRIENDS) && told(seen.user, friend)
}

async fn greet(seen: &Seen) {
    if !greets(seen) {
        return;
    }
    let name = match &seen.name {
        Some(name) => Some(name.clone()),
        None => call_window::name_of(seen.user).await,
    };
    let Some(name) = name.filter(|_| greets(seen)) else {
        return;
    };
    let line = LINES.get() + 1;
    LINES.set(line);
    if !say(Some(&format!("{name} joined"))) {
        return;
    }
    sleep(LINE_MS).await;
    if LINES.get() == line {
        say(None);
    }
}

fn say(text: Option<&str>) -> bool {
    LINE.with_borrow_mut(|line| {
        if line.is_none() && text.is_some() {
            *line = take("voice-line").ok().and_then(|switch| {
                Some(Line {
                    panel: add_user_panel(None).ok()?,
                    _switch: switch,
                })
            });
        }
        let Some(line) = line else {
            return false;
        };
        let panel = text.map(|text| Panel {
            image: None,
            title: text.to_owned(),
            subtitle: String::new(),
            progress: None,
            buttons: Vec::new(),
        });
        line.panel.update(panel.as_ref());
        true
    })
}
