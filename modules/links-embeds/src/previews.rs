use std::cell::{Cell as Flag, RefCell};
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

use plumecord_sdk::{Pacer, retry_after_ms};

use crate::exports::sunbird::plugin::rewrite_handler::Verdict;
use crate::links::{
    self, Access, Linked, ListMode, MessageLink, Overwrite, Picture, Place, allowed, can_read,
    discord_media, embeds_json, frame_json, message_links, plain,
};
use crate::sunbird::plugin::discord::{Interceptor, Method, Route, get, observe};
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::gateway::{Filter, GatewayError, Payload, Subscription};
use crate::sunbird::plugin::host::{current_user, defer, now, sleep};
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::{enqueue, intercept, set_raw_json};
use crate::sunbird::plugin::settings::{Choice, Kind, Select, Spec, Value, get as setting};
use crate::sunbird::plugin::stores::{Cell, find_message, sql};
use crate::sunbird::plugin::ui::{Decorator, Piece, Rendered, decorate};
use crate::{Hook, Toggle, is_on, replies};
use sunbird_sdk::{Api, Event};

const GAP_MS: u64 = 1_000;
const HISTORY_MS: u32 = 500;
const SAVED_MS: u32 = 5_000;
const LONGEST_SLEEP_MS: u64 = 3_600_000;
const MOST_FOUND: usize = 500;
const MOST_SHOWN: usize = 500;
const MOST_WAITING: usize = 100;
const MOST_REFUSED: u8 = 3;
const SUPPRESS_EMBEDS: u64 = 1 << 2;
const IS_SPOILER: u64 = 1 << 3;
const LIST_MODE: &str = "listMode";
const ID_LIST: &str = "idList";
const SMALL: &str = "automodEmbeds";
const WHITELIST: &str = "whitelist";

const PLACE: &str = "SELECT CAST(c.v AS TEXT), CAST(p.v AS TEXT), \
    json_extract(CAST(g.v AS TEXT), '$.properties.owner_id'), \
    json_extract(CAST(g.v AS TEXT), '$.roles'), json_extract(CAST(m.v AS TEXT), '$.roles'), \
    json_extract(CAST(g.v AS TEXT), '$.properties.icon'), CAST(u.v AS TEXT), \
    json_extract(CAST(g.v AS TEXT), '$.properties.name') \
    FROM channels c LEFT JOIN guilds g ON g.k = ?2 LEFT JOIN members m ON m.k = ?2 || ':' || ?3 \
    LEFT JOIN channels p ON p.k = ?2 || ':' || printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER)) \
    LEFT JOIN users u ON u.k = printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.recipient_ids[0]') AS INTEGER)) \
    WHERE c.k = ?2 || ':' || ?1 LIMIT 1";

struct Hooks {
    _events: Vec<Subscription>,
    _history: Interceptor,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Preview,
    Reply,
    Tip,
}

impl Want {
    fn is_on(self) -> bool {
        is_on(match self {
            Self::Preview => Toggle::MessageLinkEmbeds,
            Self::Reply => Toggle::ValidReply,
            Self::Tip => Toggle::MessageLinkTooltip,
        })
    }
}

pub struct Original {
    pub linked: Linked,
    pub names: Vec<(u64, String)>,
    pub quote: Option<String>,
    pub row: Option<String>,
}

struct Shown {
    id: u64,
    channel: u64,
    guild: Option<u64>,
    author: u64,
    links: Vec<MessageLink>,
    own: Vec<String>,
    suppressed: bool,
    previewed: bool,
}

struct Found {
    link: MessageLink,
    original: Original,
    place: Place,
}

struct Job {
    link: MessageLink,
    holder: u64,
    history: bool,
    want: Want,
}

#[derive(Default)]
struct State {
    shown: VecDeque<Shown>,
    found: VecDeque<Found>,
    waiting: VecDeque<Job>,
    gone: HashSet<u64>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static WATCH: RefCell<Option<Hooks>> = const { RefCell::new(None) };
    static PACER: RefCell<Pacer> = RefCell::new(Pacer::new(GAP_MS));
    static ROWS: RefCell<Option<Decorator>> = const { RefCell::new(None) };
    static BUSY: Flag<bool> = const { Flag::new(false) };
    static LOADING: Flag<Option<MessageLink>> = const { Flag::new(None) };
    static SAID: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

pub fn say_once(level: Level, text: &'static str) {
    if SAID.with_borrow_mut(|said| said.insert(text)) {
        write(level, text);
    }
}

pub fn settings() -> Vec<Spec> {
    let choice = |value: &str, label: &str| Choice {
        value: value.to_owned(),
        label: label.to_owned(),
    };
    vec![
        Spec {
            key: SMALL.to_owned(),
            title: "Short preview".to_owned(),
            description: Some("Author, text and pictures only".to_owned()),
            kind: Kind::Select(Select {
                options: vec![
                    choice("never", "Never"),
                    choice("prefer", "When nothing gets left out"),
                    choice("always", "Always"),
                ],
                default: "never".to_owned(),
            }),
        },
        Spec {
            key: LIST_MODE.to_owned(),
            title: "Servers, channels and people below".to_owned(),
            description: Some("What happens to links to their messages".to_owned()),
            kind: Kind::Select(Select {
                options: vec![
                    choice("blacklist", "Never preview them"),
                    choice(WHITELIST, "Only preview them"),
                ],
                default: "blacklist".to_owned(),
            }),
        },
        Spec {
            key: ID_LIST.to_owned(),
            title: "IDs".to_owned(),
            description: Some("Server, channel or user IDs, separated by commas".to_owned()),
            kind: Kind::Text(String::new()),
        },
    ]
}

pub fn watch() -> Result<(), String> {
    if WATCH.with_borrow(Option::is_none) {
        WATCH.set(Some(hooks()?));
    }
    Ok(())
}

pub fn sync() {
    let on = |want: Want| want.is_on();
    if ![Want::Preview, Want::Reply, Want::Tip].into_iter().any(on) {
        WATCH.take();
    }
    if !Want::Preview.is_on() {
        take_back();
    }
    if Want::Preview.is_on() || Want::Tip.is_on() {
        let held = ROWS.with_borrow(Option::is_some);
        if !held {
            match decorate(Hook::Row.into(), "message-embed", 0) {
                Ok(rows) => ROWS.set(Some(rows)),
                Err(_) => say_once(
                    Level::Info,
                    "message links: this Discord version draws no messages elsewhere, they show as text",
                ),
            }
        }
    } else {
        ROWS.take();
    }
}

pub fn redraw_row(id: Option<u64>) {
    ROWS.with_borrow(|rows| {
        if let Some(rows) = rows {
            rows.invalidate(id);
        }
    });
}

fn draws_row(original: &Original) -> bool {
    let whole = original.linked.files == 0 && original.linked.embeds.is_empty();
    let small = match setting(SMALL) {
        Value::Text(small) => small == "always" || small == "prefer" && whole,
        _ => false,
    };
    !small && original.row.is_some() && ROWS.with_borrow(Option::is_some)
}

pub fn tip_is_loading(id: u64) -> bool {
    LOADING.get().is_some_and(|link| link.message == id)
        || STATE.with_borrow(|state| {
            state
                .waiting
                .iter()
                .any(|job| job.want == Want::Tip && job.link.message == id)
        })
}

fn stop_loading() {
    if let Some(link) = LOADING.take() {
        replies::redraw(Some(link.message));
    }
}

pub fn render_row(id: u64) -> Option<Rendered> {
    let text = STATE.with_borrow(|state| {
        state
            .found
            .iter()
            .find(|found| found.link.message == id)
            .and_then(|found| found.original.row.clone())
    });
    let text = text.or_else(|| replies::row(id))?;
    Some(Rendered {
        pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
        }],
        tint: None,
    })
}

fn hooks() -> Result<Hooks, String> {
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let events = [
        (Hook::Create, Event::MessageCreate),
        (Hook::Update, Event::MessageUpdate),
        (Hook::Delete, Event::MessageDelete),
    ]
    .into_iter()
    .map(|(hook, event)| intercept(hook.into(), event.name(), all))
    .collect::<Result<Vec<_>, _>>()
    .map_err(
        |_| "this Discord version does not hand out messages, so links and replies stay as they are",
    )?;
    Ok(Hooks {
        _events: events,
        _history: observe(
            Hook::History.into(),
            &Route {
                method: Some(Method::Get),
                endpoint: Api::Messages.into(),
            },
        ),
    })
}

fn listed(link: &MessageLink, author: u64) -> bool {
    let text = |key| match setting(key) {
        Value::Text(text) => text,
        _ => String::new(),
    };
    let mode = if text(LIST_MODE) == WHITELIST {
        ListMode::Whitelist
    } else {
        ListMode::Blacklist
    };
    allowed(link, author, mode, &links::parse_ids(&text(ID_LIST)))
}

pub fn text(json: &Json, key: &str) -> Option<String> {
    json.get(key)?.text().filter(|text| !text.is_empty())
}

pub fn unsigned(json: &Json, key: &str) -> Option<u64> {
    json.get(key)?.unsigned()
}

pub fn items(json: &Json, key: &str) -> Vec<Json> {
    json.get(key).map_or_default(|list| list.items())
}

impl State {
    fn found(&self, link: &MessageLink) -> Option<&Found> {
        self.found.iter().find(|found| found.link == *link)
    }

    fn note(&mut self, message: &Json) -> Option<u64> {
        let id = unsigned(message, "id")?;
        let old = self
            .shown
            .iter()
            .position(|shown| shown.id == id)
            .and_then(|at| self.shown.remove(at));
        let content = message.get("content").and_then(|content| content.text());
        let channel = unsigned(message, "channel_id")?;
        let author = message
            .get("author")
            .and_then(|author| unsigned(&author, "id"))
            .or_else(|| old.as_ref().map(|old| old.author))?;
        let links = match (&content, &old) {
            (Some(content), _) => message_links(content)
                .into_iter()
                .filter(|link| (link.channel, link.message) != (channel, id))
                .filter(|link| listed(link, author))
                .collect::<Vec<_>>(),
            (None, Some(old)) => old.links.clone(),
            (None, None) => return None,
        };
        if links.is_empty() {
            return None;
        }
        let ours = links.iter().map(MessageLink::url).collect::<Vec<_>>();
        let own = match (message.get("embeds"), &old) {
            (Some(embeds), _) => embeds
                .items()
                .iter()
                .filter(|embed| text(embed, "url").is_none_or(|url| !ours.contains(&url)))
                .map(Json::to_text)
                .collect(),
            (None, Some(old)) => old.own.clone(),
            (None, None) => Vec::new(),
        };
        let suppressed = unsigned(message, "flags").map_or_else(
            || old.as_ref().is_some_and(|old| old.suppressed),
            |flags| flags & SUPPRESS_EMBEDS != 0,
        );
        if self.shown.len() >= MOST_SHOWN {
            self.shown.pop_front();
        }
        self.shown.push_back(Shown {
            id,
            channel,
            guild: unsigned(message, "guild_id").or_else(|| old.as_ref().and_then(|old| old.guild)),
            author,
            links,
            own,
            suppressed,
            previewed: old.is_some_and(|old| old.previewed),
        });
        Some(id)
    }

    fn embeds(&self, shown: &Shown) -> Option<String> {
        if shown.suppressed {
            return None;
        }
        let ours = shown
            .links
            .iter()
            .filter_map(|link| self.found(link))
            .filter(|found| !found.place.age_restricted || found.link.channel == shown.channel)
            .flat_map(|found| {
                if draws_row(&found.original) {
                    vec![frame_json(&found.link, &found.place)]
                } else {
                    embeds_json(&found.link, &found.original.linked, &found.place)
                }
            })
            .collect::<Vec<_>>();
        (!ours.is_empty()).then(|| {
            let all = ours.iter().chain(&shown.own).cloned().collect::<Vec<_>>();
            format!("[{}]", all.join(","))
        })
    }

    fn wait_for(&mut self, id: u64, history: bool) -> bool {
        let Some(shown) = self.shown.iter().find(|shown| shown.id == id) else {
            return false;
        };
        if shown.suppressed {
            return false;
        }
        let holder = shown.channel;
        let mut missing = shown
            .links
            .iter()
            .filter(|link| self.found(link).is_none())
            .filter(|link| !PACER.with_borrow(|pacer| pacer.is_failed(key(link))))
            .filter(|link| {
                !self
                    .waiting
                    .iter()
                    .any(|job| job.link == **link && job.want == Want::Preview)
            })
            .copied()
            .collect::<Vec<_>>();
        if !history {
            missing.reverse();
        }
        for link in missing {
            if self.waiting.len() >= MOST_WAITING {
                self.waiting.pop_back();
            }
            let job = Job {
                link,
                holder,
                history,
                want: Want::Preview,
            };
            if history {
                self.waiting.push_back(job);
            } else {
                self.waiting.push_front(job);
            }
        }
        !self.waiting.is_empty()
    }

    fn update(&mut self, id: u64) -> Option<String> {
        let at = self.shown.iter().position(|shown| shown.id == id)?;
        let embeds = self.embeds(&self.shown[at])?;
        let shown = &mut self.shown[at];
        shown.previewed = true;
        Some(partial(shown, &embeds))
    }
}

fn partial(shown: &Shown, embeds: &str) -> String {
    let guild = shown
        .guild
        .map_or_default(|guild| format!("\"guild_id\":\"{guild}\","));
    format!(
        "{{\"id\":\"{}\",\"channel_id\":\"{}\",{guild}\"embeds\":{embeds}}}",
        shown.id, shown.channel
    )
}

fn key(link: &MessageLink) -> u64 {
    let mut hasher = DefaultHasher::new();
    link.hash(&mut hasher);
    hasher.finish()
}

pub fn queue(link: MessageLink, want: Want) -> bool {
    if PACER.with_borrow(|pacer| pacer.is_failed(key(&link))) {
        if want == Want::Reply && STATE.with_borrow(|state| state.gone.contains(&link.message)) {
            replies::gone(&link);
        }
        return false;
    }
    STATE.with_borrow_mut(|state| {
        let known = |job: &Job| job.link == link && job.want == want;
        if !state.waiting.iter().any(known) && state.waiting.len() < MOST_WAITING {
            state.waiting.push_back(Job {
                link,
                holder: 0,
                history: false,
                want,
            });
        }
    });
    true
}

fn watches_replies() -> bool {
    Want::Reply.is_on() || Want::Tip.is_on()
}

pub fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
    if tag == Hook::Delete {
        if let Some(id) = payload.id() {
            replies::deleted(id);
            STATE.with_borrow_mut(|state| state.shown.retain(|shown| shown.id != id));
        }
        return Verdict::Keep;
    }
    if watches_replies() && replies::note(&payload.json()) {
        defer(Hook::Load.into(), 0);
    }
    if !Want::Preview.is_on() {
        return Verdict::Keep;
    }
    let known = payload.id().is_some_and(|id| {
        STATE.with_borrow(|state| state.shown.iter().any(|shown| shown.id == id))
    });
    if !known
        && !payload
            .content()
            .is_some_and(|content| content.contains("/channels/"))
    {
        return Verdict::Keep;
    }
    let message = payload.json();
    let (embeds, load) = STATE.with_borrow_mut(|state| {
        let Some(id) = state.note(&message) else {
            return (None, false);
        };
        let load = state.wait_for(id, false);
        let embeds = state.shown.back().and_then(|shown| state.embeds(shown));
        (embeds, load)
    });
    if let Some(embeds) = embeds
        && (tag == Hook::Create || message.get("embeds").is_some())
        && message.set("embeds", &embeds)
        && set_raw_json(payload, &message.to_text()).is_ok()
    {
        STATE.with_borrow_mut(|state| {
            if let Some(shown) = state.shown.back_mut() {
                shown.previewed = true;
            }
        });
        added();
    }
    if load {
        defer(Hook::Load.into(), 0);
    }
    Verdict::Keep
}

fn added() {
    say_once(
        Level::Info,
        "message links: added a preview to a message, told once",
    );
}

fn deliver(id: u64, last: bool) {
    let Some(update) = STATE.with_borrow_mut(|state| state.update(id)) else {
        return;
    };
    match enqueue(Event::MessageUpdate.name(), &update) {
        Ok(()) => added(),
        Err(GatewayError::Refused) if !last => defer(Hook::Again.into(), id),
        Err(err) => write(
            Level::Warn,
            &format!("message links: a preview was not taken ({err:?})"),
        ),
    }
}

pub async fn again(id: u64) {
    sleep(SAVED_MS).await;
    if is_on(Toggle::MessageLinkEmbeds) {
        deliver(id, true);
    }
}

pub async fn history(channel: Option<u64>, status: u16, body: &Body) {
    if status != 200 {
        return;
    }
    if watches_replies() {
        let load = body
            .messages()
            .iter()
            .filter(|message| replies::note(&message.json()))
            .count();
        if load > 0 {
            defer(Hook::Load.into(), 0);
        }
    }
    if !Want::Preview.is_on() {
        return;
    }
    let ids = STATE.with_borrow_mut(|state| {
        state
            .waiting
            .retain(|job| !job.history || Some(job.holder) == channel);
        body.messages()
            .iter()
            .filter(|message| {
                message
                    .content()
                    .is_some_and(|content| content.contains("/channels/"))
            })
            .filter_map(|message| state.note(&message.json()))
            .collect::<Vec<_>>()
    });
    if ids.is_empty() {
        return;
    }
    let user = current_user();
    sleep(HISTORY_MS).await;
    if !is_on(Toggle::MessageLinkEmbeds) || current_user() != user {
        return;
    }
    for &id in &ids {
        deliver(id, false);
        STATE.with_borrow_mut(|state| state.wait_for(id, true));
    }
    load().await;
}

pub async fn load() {
    if BUSY.replace(true) {
        return;
    }
    let mut refused = 0;
    while let Some(job) = STATE.with_borrow_mut(|state| state.waiting.pop_front()) {
        stop_loading();
        if !job.want.is_on() {
            continue;
        }
        let link = job.link;
        LOADING.set((job.want == Want::Tip).then_some(link));
        if PACER.with_borrow(|pacer| pacer.is_failed(key(&link))) {
            continue;
        }
        if STATE.with_borrow(|state| state.found(&link).is_none()) {
            let user = current_user();
            let Some(place) = place(&link).await else {
                say_once(
                    Level::Info,
                    "message links: left out a link into a channel this account can't read, told once",
                );
                continue;
            };
            let original = match stored(&link).await {
                Some(original) => Asked::Found(Box::new(original)),
                None => ask(&link, user, job.want).await,
            };
            match original {
                Asked::Found(original) if current_user() == user => {
                    refused = 0;
                    STATE.with_borrow_mut(|state| {
                        if state.found.len() >= MOST_FOUND {
                            state.found.pop_front();
                        }
                        state.found.push_back(Found {
                            link,
                            original: *original,
                            place,
                        });
                    });
                }
                Asked::Wait if refused < MOST_REFUSED => {
                    refused += 1;
                    STATE.with_borrow_mut(|state| state.waiting.push_front(job));
                    continue;
                }
                Asked::Wait => {
                    write(
                        Level::Warn,
                        "message links: Discord keeps asking to wait, the links on screen get no preview",
                    );
                    STATE.with_borrow_mut(|state| state.waiting.clear());
                    break;
                }
                Asked::Gone if current_user() == user => {
                    STATE.with_borrow_mut(|state| {
                        if state.gone.len() >= MOST_FOUND {
                            state.gone.clear();
                        }
                        state.gone.insert(link.message);
                    });
                    replies::gone(&link);
                    continue;
                }
                Asked::Found(_) | Asked::Gone | Asked::Nothing => continue,
            }
        }
        STATE.with_borrow(|state| {
            if let Some(found) = state.found(&link) {
                replies::loaded(&link, &found.original, &found.place);
            }
        });
        redraw_row(Some(link.message));
        let holders = STATE.with_borrow(|state| {
            state
                .shown
                .iter()
                .filter(|shown| shown.links.contains(&link))
                .map(|shown| shown.id)
                .collect::<Vec<_>>()
        });
        for id in holders {
            deliver(id, false);
        }
    }
    stop_loading();
    BUSY.set(false);
}

enum Asked {
    Found(Box<Original>),
    Gone,
    Nothing,
    Wait,
}

async fn ask(link: &MessageLink, user: Option<u64>, want: Want) -> Asked {
    let Some(start) = PACER.with_borrow_mut(|pacer| pacer.next(now())) else {
        return Asked::Nothing;
    };
    loop {
        let left = start.saturating_sub(now()).min(LONGEST_SLEEP_MS);
        let Ok(left @ 1..) = u32::try_from(left) else {
            break;
        };
        sleep(left).await;
    }
    if !want.is_on() || current_user() != user {
        PACER.with_borrow_mut(|pacer| pacer.done(now()));
        return Asked::Nothing;
    }
    say_once(
        Level::Info,
        "message links: asked Discord for a linked message, told once",
    );
    let answer = get(format!(
        "/channels/{}/messages?around={}&limit=1",
        link.channel, link.message
    ))
    .await;
    PACER.with_borrow_mut(|pacer| {
        let at = now();
        pacer.done(at);
        let Ok(response) = answer else {
            return Asked::Nothing;
        };
        let body = Json::parse(&response.body);
        match response.status {
            200 => {
                let near = body.map_or_default(|body| body.items());
                let linked = near
                    .iter()
                    .find(|message| unsigned(message, "id") == Some(link.message));
                if let Some(original) = linked.and_then(original) {
                    return Asked::Found(Box::new(original));
                }
                pacer.failed(key(link));
                if linked.is_some() || near.is_empty() {
                    Asked::Nothing
                } else {
                    Asked::Gone
                }
            }
            429 => {
                let pause = retry_after_ms(body.and_then(|body| body.get("retry_after")?.number()));
                pacer.pause_until(at.saturating_add(pause));
                write(
                    Level::Warn,
                    &format!("message links: Discord asked to wait {pause} ms"),
                );
                Asked::Wait
            }
            400..500 => {
                pacer.failed(key(link));
                Asked::Nothing
            }
            _ => Asked::Nothing,
        }
    })
}

async fn stored(link: &MessageLink) -> Option<Original> {
    let message = find_message(link.message).await?;
    if message.channel() != Some(link.channel) {
        return None;
    }
    original(&message.json())
}

fn cell(row: &[Cell], at: usize) -> Option<Json> {
    match row.get(at)? {
        Cell::Text(text) => Json::parse(text),
        _ => None,
    }
}

fn ids(list: &Json) -> Vec<u64> {
    list.items().iter().filter_map(Json::unsigned).collect()
}

async fn place(link: &MessageLink) -> Option<Place> {
    let me = current_user()?;
    let guild = link.guild.unwrap_or_default();
    let args = [link.channel, guild, me].map(|id| format!("{id:020}"));
    let rows = sql(PLACE.to_owned(), args.to_vec())
        .await
        .inspect_err(|_| {
            say_once(
                Level::Warn,
                "message links: the channel list can't be read, links get no preview, told once",
            );
        })
        .ok()?;
    let row = rows.rows.first()?;
    let channel = cell(row, 0)?;
    let parent = cell(row, 1);
    let kind = unsigned(&channel, "type")?;
    let flag = |json: &Json| json.get("nsfw").and_then(|flag| flag.boolean()) == Some(true);
    let (title, icon) = heading(link, kind, &channel, row);
    let place = Place {
        title,
        icon,
        age_restricted: flag(&channel) || parent.as_ref().is_some_and(flag),
    };
    if link.guild.is_none() {
        return matches!(kind, 1 | 3).then_some(place);
    }
    let thread = matches!(kind, 10..=12);
    let ruled = if thread { parent? } else { channel };
    let bits = |json: &Json, key| unsigned(json, key).unwrap_or_default();
    let roles = cell(row, 3)?;
    let roles = match roles.kind() {
        JsonKind::Object => roles.entries().into_iter().map(|(_, role)| role).collect(),
        _ => roles.items(),
    };
    let access = Access {
        me,
        owner: match row.get(2) {
            Some(Cell::Text(owner)) => owner.parse().ok(),
            _ => None,
        },
        guild,
        roles: roles
            .iter()
            .filter_map(|role| Some((unsigned(role, "id")?, unsigned(role, "permissions")?)))
            .collect(),
        mine: cell(row, 4).as_ref().map(ids),
        overwrites: items(&ruled, "permission_overwrites")
            .iter()
            .filter_map(|rule| {
                Some(Overwrite {
                    id: unsigned(rule, "id")?,
                    member: unsigned(rule, "type")? == 1,
                    allow: bits(rule, "allow"),
                    deny: bits(rule, "deny"),
                })
            })
            .collect(),
        voice: matches!(kind, 2 | 13),
    };
    can_read(&access).then_some(place)
}

fn picture(media: &Json) -> Option<Picture> {
    let (url, proxy_url) = discord_media(text(media, "url"), text(media, "proxy_url"))?;
    Some(Picture {
        url,
        proxy_url,
        width: unsigned(media, "width"),
        height: unsigned(media, "height"),
    })
}

fn shown_picture(file: &Json) -> Option<Picture> {
    let shown = text(file, "content_type").is_some_and(|kind| kind.starts_with("image/"))
        && unsigned(file, "flags").unwrap_or_default() & IS_SPOILER == 0
        && text(file, "filename").is_none_or(|name| !name.starts_with("SPOILER_"));
    shown.then(|| picture(file)).flatten()
}

fn embed_picture(embed: &Json) -> Option<Picture> {
    let image = embed.get("image").as_ref().and_then(picture);
    image.or_else(|| {
        let kind = text(embed, "type")?;
        matches!(kind.as_str(), "image" | "gifv")
            .then(|| picture(&embed.get("thumbnail")?))
            .flatten()
    })
}

fn embed_text(embed: &Json) -> Option<String> {
    let title = text(embed, "title").map(|title| format!("**{}**", plain(&title)));
    let parts = [title, text(embed, "description")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

fn heading(
    link: &MessageLink,
    kind: u64,
    channel: &Json,
    row: &[Cell],
) -> (String, Option<String>) {
    let name = text(channel, "name");
    if let Some(guild) = link.guild {
        let icon = match row.get(5) {
            Some(Cell::Text(hash)) => image_url("icons", guild, hash),
            _ => None,
        };
        let server = match row.get(7) {
            Some(Cell::Text(server)) if !server.is_empty() => server,
            _ => "Server",
        };
        let title = name.map_or_else(|| server.to_owned(), |name| format!("{server} - #{name}"));
        return (title, icon);
    }
    let (label, name, icon) = if kind == 3 {
        let icon = text(channel, "icon");
        let icon = icon.and_then(|hash| image_url("channel-icons", link.channel, &hash));
        ("Group DM", name, icon)
    } else {
        let person = cell(row, 6);
        let name = person
            .as_ref()
            .and_then(|person| text(person, "global_name").or_else(|| text(person, "username")))
            .map(|name| format!("@{name}"));
        ("Direct Message", name, person.as_ref().and_then(avatar))
    };
    let title = name.map_or_else(|| label.to_owned(), |name| format!("{label} - {name}"));
    (title, icon)
}

fn image_url(folder: &str, id: u64, hash: &str) -> Option<String> {
    hash.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        .then(|| format!("https://cdn.discordapp.com/{folder}/{id}/{hash}.png?size=64"))
}

fn avatar(author: &Json) -> Option<String> {
    let id = unsigned(author, "id")?;
    let own = text(author, "avatar").and_then(|hash| image_url("avatars", id, &hash));
    Some(own.unwrap_or_else(|| {
        format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (id >> 22) % 6
        )
    }))
}

fn original(message: &Json) -> Option<Original> {
    Some(Original {
        linked: linked(message)?,
        names: if Want::Tip.is_on() {
            replies::names(message)
        } else {
            Vec::new()
        },
        quote: Want::Reply
            .is_on()
            .then(|| replies::quote(message))
            .flatten(),
        row: row(message),
    })
}

pub fn row(message: &Json) -> Option<String> {
    if ROWS.with_borrow(Option::is_none) {
        return None;
    }
    let copy = Json::parse(&message.to_text())?;
    let embeds = items(message, "embeds")
        .iter()
        .filter(|embed| text(embed, "url").is_none_or(|url| message_links(&url).is_empty()))
        .map(Json::to_text)
        .collect::<Vec<_>>();
    copy.set("embeds", &format!("[{}]", embeds.join(",")));
    Some(copy.to_text())
}

fn linked(message: &Json) -> Option<Linked> {
    let author = message.get("author")?;
    let files = items(message, "attachments");
    let embeds = items(message, "embeds");
    let mut pictures = files.iter().filter_map(shown_picture).collect::<Vec<_>>();
    let left = files.len() - pictures.len();
    pictures.extend(embeds.iter().filter_map(embed_picture));
    Some(Linked {
        author: text(&author, "global_name").or_else(|| text(&author, "username"))?,
        content: text(message, "content").unwrap_or_default(),
        files: left,
        pictures,
        embeds: embeds.iter().filter_map(embed_text).collect(),
        timestamp: text(message, "timestamp").filter(|time| {
            let time = time.as_bytes();
            time.len() >= 19 && time[4] == b'-' && time[10] == b'T' && time.is_ascii()
        }),
    })
}

pub fn forget() {
    STATE.take();
}

fn take_back() {
    let shown = STATE.with_borrow_mut(|state| {
        state.waiting.retain(|job| job.want != Want::Preview);
        std::mem::take(&mut state.shown)
    });
    for shown in shown.iter().filter(|shown| shown.previewed) {
        let _ = enqueue(
            Event::MessageUpdate.name(),
            &partial(shown, &format!("[{}]", shown.own.join(","))),
        );
    }
}
