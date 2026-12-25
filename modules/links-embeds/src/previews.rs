use std::cell::{Cell as Flag, RefCell};
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

use plumecord_sdk::{default_avatar, in_front};

use crate::exports::sunbird::plugin::rewrite_handler::Verdict;
use crate::host::say_once;
use crate::json::{flag, items, text, unsigned};
use crate::links::{
    self, Access, Linked, ListMode, MessageLink, Overwrite, Picture, Place, allowed, can_read,
    discord_media, embeds_json, frame_json, message_links, plain,
};
use crate::sunbird::plugin::discord::{Interceptor, Method, Route, get, observe};
use crate::sunbird::plugin::entities::{Body, Message};
use crate::sunbird::plugin::gateway::{Filter, GatewayError, Payload, Subscription};
use crate::sunbird::plugin::host::{current_user, defer, sleep};
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::{enqueue, intercept, set_raw_json};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::stores::{Cell, find_message, sql};
use crate::sunbird::plugin::ui::{Decorator, Piece, Rendered, current_place, decorate};
use crate::{Hook, Toggle, fields, is_on, people, replies};
use sunbird_sdk::{Api, Event};

const FIRST: &str = "#first";
const HISTORY_MS: u32 = 500;
const SAVED_MS: u32 = 5_000;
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

const CACHED: &str = "SELECT CAST(v AS TEXT) FROM messages WHERE k > ? AND k < ? \
    ORDER BY k DESC LIMIT 100";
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Nobody,
    Discord,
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
    pub author: Option<u64>,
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
    sent: Option<u64>,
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
    ask: Ask,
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
    static FAILED: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static ROWS: RefCell<Option<Decorator>> = const { RefCell::new(None) };
    static BUSY: Flag<bool> = const { Flag::new(false) };
    static LOADING: Flag<Option<MessageLink>> = const { Flag::new(None) };
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::select(
            SMALL,
            "Short preview",
            "Author, text and pictures only",
            &[
                ("never", "Never"),
                ("prefer", "When nothing gets left out"),
                ("always", "Always"),
            ],
        ),
        fields::select(
            LIST_MODE,
            "Servers, channels and people below",
            "What happens to links to their messages",
            &[
                ("blacklist", "Never preview them"),
                (WHITELIST, "Only preview them"),
            ],
        ),
        fields::text(
            ID_LIST,
            "IDs",
            "Server, channel or user IDs, separated by commas",
            "",
        ),
    ]
}

pub fn watch() -> Result<(), String> {
    if WATCH.with_borrow(Option::is_none) {
        WATCH.set(Some(hooks()?));
    }
    Ok(())
}

pub fn sync() {
    if !Want::Preview.is_on() && !watches_replies() {
        WATCH.take();
    }
    if !Want::Preview.is_on() {
        take_back();
    }
    if Want::Preview.is_on() || watches_replies() {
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
    let small = fields::text_of(SMALL);
    let small = small == "always" || small == "prefer" && whole;
    !small && original.row.is_some() && ROWS.with_borrow(Option::is_some)
}

pub fn tip_is_loading(id: u64) -> bool {
    LOADING.get().is_some_and(|link| link.message == id)
        || STATE.with_borrow(|state| {
            state.waiting.iter().any(|job| {
                job.want == Want::Tip && job.ask == Ask::Discord && job.link.message == id
            })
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
            .find(|found| {
                found.link.message == id
                    && !people::left_out(found.original.author)
                    && state.may_show(found)
            })
            .and_then(|found| found.original.row.clone())
    });
    let text = text.or_else(|| replies::row(id));
    if text.is_none() && !replies::is_left_out(id) {
        replies::pointed(id);
    }
    text.map(rendered)
}

pub fn rendered(text: String) -> Rendered {
    Rendered {
        pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
        }],
        tint: None,
    }
}

fn hooks() -> Result<Hooks, String> {
    let all = Filter::default();
    let events = [
        (Hook::Create, Event::MessageCreate),
        (Hook::Update, Event::MessageUpdate),
        (Hook::Delete, Event::MessageDelete),
    ]
    .into_iter()
    .map(|(hook, event)| intercept(hook.into(), &in_front(event.name()), all))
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
    let mode = if fields::text_of(LIST_MODE) == WHITELIST {
        ListMode::Whitelist
    } else {
        ListMode::Blacklist
    };
    allowed(
        link,
        author,
        mode,
        &links::parse_ids(&fields::text_of(ID_LIST)),
    )
}

impl State {
    fn may_show(&self, found: &Found) -> bool {
        !found.place.age_restricted
            || replies::is_near(found.link.message)
            || self.shown.iter().any(|shown| {
                shown.channel == found.link.channel && shown.links.contains(&found.link)
            })
    }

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
            sent: old.and_then(|old| old.sent),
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
            .filter(|link| listed(link, shown.author))
            .filter_map(|link| self.found(link))
            .filter(|found| !found.place.age_restricted || found.link.channel == shown.channel)
            .filter(|found| !people::left_out(found.original.author))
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
            .filter(|link| listed(link, shown.author) && self.found(link).is_none())
            .filter(|link| !is_failed(link))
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
                ask: Ask::Discord,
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
        shown.sent = Some(hashed(&embeds));
        Some(preview(shown, &embeds))
    }

    fn outdated(&mut self, id: u64) -> Option<String> {
        let at = self.shown.iter().position(|shown| shown.id == id)?;
        let embeds = self.embeds(&self.shown[at]);
        let shown = &mut self.shown[at];
        let sent = embeds.as_deref().map(hashed);
        if sent == shown.sent || shown.suppressed {
            return None;
        }
        shown.sent = sent;
        let embeds = embeds.unwrap_or_else(|| shown.bare());
        Some(preview(shown, &embeds))
    }
}

pub fn partial(id: u64, channel: u64, guild: Option<u64>, field: &str, value: &str) -> String {
    let guild = guild.map_or_default(|guild| format!("\"guild_id\":\"{guild}\","));
    format!("{{\"id\":\"{id}\",\"channel_id\":\"{channel}\",{guild}\"{field}\":{value}}}")
}

fn preview(shown: &Shown, embeds: &str) -> String {
    partial(shown.id, shown.channel, shown.guild, "embeds", embeds)
}

impl Shown {
    fn bare(&self) -> String {
        format!("[{}]", self.own.join(","))
    }
}

fn hashed(value: &(impl Hash + ?Sized)) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn key(link: &MessageLink) -> u64 {
    hashed(link)
}

pub fn queue(link: MessageLink, want: Want, ask: Ask) -> bool {
    if is_failed(&link) {
        if want == Want::Reply && STATE.with_borrow(|state| state.gone.contains(&link.message)) {
            replies::gone(&link);
        }
        return false;
    }
    STATE.with_borrow_mut(|state| {
        let known = |job: &Job| job.link == link && job.want == want && job.ask == ask;
        if state.waiting.iter().any(known) {
            return;
        }
        let job = Job {
            link,
            holder: 0,
            history: false,
            want,
            ask,
        };
        if ask == Ask::Discord {
            if state.waiting.len() >= MOST_WAITING {
                state.waiting.pop_back();
            }
            state.waiting.push_front(job);
        } else if state.waiting.len() < MOST_WAITING {
            state.waiting.push_back(job);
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
                shown.sent = Some(hashed(&embeds));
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
    match enqueue(&in_front(Event::MessageUpdate.name()), &update) {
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
    let messages = body
        .messages()
        .iter()
        .filter(|message| {
            watches_replies()
                || message
                    .content()
                    .is_some_and(|content| content.contains("/channels/"))
        })
        .map(Message::json)
        .collect::<Vec<_>>();
    if watches_replies() {
        let load = messages
            .iter()
            .filter(|message| replies::note(message))
            .count();
        if load > 0 {
            defer(Hook::Load.into(), 0);
        }
    }
    preview_page(channel, &messages).await;
}

pub async fn catch_up() {
    if !Want::Preview.is_on() && !watches_replies() {
        return;
    }
    replies::point_again();
    let Some(channel) = current_place().channel else {
        return;
    };
    let user = current_user();
    let range = [':', ';'].map(|end| format!("{channel:020}{end}")).to_vec();
    let rows = match sql(CACHED.to_owned(), range).await {
        Ok(found) => found.rows,
        Err(err) => {
            write(
                Level::Info,
                &format!("message links: the open channel is not read ({err:?})"),
            );
            return;
        }
    };
    if current_user() != user {
        return;
    }
    let messages = rows
        .iter()
        .filter_map(|row| cell(row, 0))
        .collect::<Vec<_>>();
    if watches_replies() {
        for message in &messages {
            replies::remember(message);
        }
    }
    preview_page(Some(channel), &messages).await;
}

async fn preview_page(channel: Option<u64>, messages: &[Json]) {
    if !Want::Preview.is_on() {
        return;
    }
    let ids = STATE.with_borrow_mut(|state| {
        state
            .waiting
            .retain(|job| !job.history || Some(job.holder) == channel);
        messages
            .iter()
            .filter_map(|message| state.note(message))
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

fn is_failed(link: &MessageLink) -> bool {
    FAILED.with_borrow(|failed| failed.contains(&key(link)))
}

fn failed(link: &MessageLink) {
    FAILED.with_borrow_mut(|failed| failed.insert(key(link)));
}

impl Job {
    fn is_pointed_at(&self) -> bool {
        self.want != Want::Preview && self.ask == Ask::Discord
    }
}

impl State {
    fn next(&mut self) -> Option<Job> {
        self.waiting.pop_front()
    }

    fn pointed_at(&mut self) -> Option<Job> {
        let at = self.waiting.iter().position(Job::is_pointed_at)?;
        self.waiting.remove(at)
    }
}

pub async fn load() {
    if BUSY.replace(true) {
        work(State::pointed_at).await;
        return;
    }
    work(State::next).await;
    stop_loading();
    BUSY.set(false);
}

async fn work(next: fn(&mut State) -> Option<Job>) {
    let mut refused = 0;
    while let Some(job) = STATE.with_borrow_mut(next) {
        stop_loading();
        if !job.want.is_on() {
            continue;
        }
        let link = job.link;
        LOADING.set((job.want == Want::Tip && job.ask == Ask::Discord).then_some(link));
        if is_failed(&link) {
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
                None if job.ask == Ask::Nobody => continue,
                None => ask(&job, user).await,
            };
            match original {
                Asked::Found(original) if current_user() == user => {
                    refused = 0;
                    STATE.with_borrow_mut(|state| {
                        if state.found(&link).is_some() {
                            return;
                        }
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
}

enum Asked {
    Found(Box<Original>),
    Gone,
    Nothing,
    Wait,
}

async fn ask(job: &Job, user: Option<u64>) -> Asked {
    let link = &job.link;
    if !job.want.is_on() || current_user() != user {
        return Asked::Nothing;
    }
    say_once(
        Level::Info,
        "message links: asked Discord for a linked message, told once",
    );
    let first = if job.is_pointed_at() { FIRST } else { "" };
    let answer = get(format!(
        "/channels/{}/messages?around={}&limit=1{first}",
        link.channel, link.message
    ))
    .await;
    let Ok(response) = answer else {
        return Asked::Nothing;
    };
    match response.status {
        200 => {
            let near = Json::parse(&response.body).map_or_default(|body| body.items());
            let linked = near
                .iter()
                .find(|message| unsigned(message, "id") == Some(link.message));
            if let Some(original) = linked.and_then(original) {
                return Asked::Found(Box::new(original));
            }
            failed(link);
            if linked.is_some() || near.is_empty() {
                Asked::Nothing
            } else {
                Asked::Gone
            }
        }
        429 => {
            write(Level::Warn, "message links: Discord asked to wait");
            Asked::Wait
        }
        400..500 => {
            failed(link);
            Asked::Nothing
        }
        _ => Asked::Nothing,
    }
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
    let restricted = |channel: &Json| flag(channel, "nsfw");
    let (title, icon) = heading(link, kind, &channel, row);
    let place = Place {
        title,
        icon,
        age_restricted: restricted(&channel) || parent.as_ref().is_some_and(restricted),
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
    Some(own.unwrap_or_else(|| default_avatar(id)))
}

fn original(message: &Json) -> Option<Original> {
    Some(Original {
        author: message
            .get("author")
            .and_then(|author| unsigned(&author, "id")),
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

#[must_use]
pub fn is_setting(key: &str) -> bool {
    [SMALL, LIST_MODE, ID_LIST].contains(&key)
}

pub async fn refresh() {
    if !Want::Preview.is_on() {
        return;
    }
    let here = current_place().channel;
    let updates = STATE.with_borrow_mut(|state| {
        state.waiting.retain(|job| job.want != Want::Preview);
        let all = state
            .shown
            .iter()
            .map(|shown| (shown.id, Some(shown.channel) == here))
            .collect::<Vec<_>>();
        let mut updates = Vec::new();
        for (id, on_screen) in all {
            if on_screen {
                state.wait_for(id, true);
            }
            updates.extend(state.outdated(id));
        }
        updates
    });
    for update in updates {
        let _ = enqueue(&in_front(Event::MessageUpdate.name()), &update);
    }
    load().await;
}

fn take_back() {
    let shown = STATE.with_borrow_mut(|state| {
        state.waiting.retain(|job| job.want != Want::Preview);
        std::mem::take(&mut state.shown)
    });
    for shown in shown.iter().filter(|shown| shown.sent.is_some()) {
        let _ = enqueue(
            &in_front(Event::MessageUpdate.name()),
            &preview(shown, &shown.bare()),
        );
    }
}
