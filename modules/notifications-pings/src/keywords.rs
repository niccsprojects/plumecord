use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use sunbird_sdk::Api;

use crate::rules::{Places, Spot, clipped};
use crate::sunbird::plugin::discord::{Interceptor, Method, Request, Route};
use crate::sunbird::plugin::discord_write::intercept_responses;
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::host::{current_user, defer, now, sleep};
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::regex::{Pattern, PatternFlags};
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::notify;
use crate::{FromJson as _, Hook, ToJson as _, editor, incoming, matches};

pub const EDIT: &str = "keywords";
pub const SHOW: &str = "keywordMatches";
pub const BUTTON: &str = "keywordButton";
const KEEP: &str = "amountToKeep";
const KEPT: &str = "keywords";
const FOUND: &str = "matches:";
const DROPPED: &str = "dropped:";
const DEFAULT_KEEP: usize = 50;
const MOST_KEPT: u16 = 500;
pub const MOST_KEYWORDS: usize = 100;
const LONGEST: usize = 500;
const TEXT_MAX: usize = 4_096;
const SAID_MAX: usize = 1_000;
const BUDGET_MS: u64 = 40;
const PAGE_BUDGET_MS: u64 = 500;
const PAGE_SLICE: usize = 10;
const CHANNELS_MAX: usize = 2_048;
const TYPED: &str = "(?#limited)";
const WORDS: &str = "(?#words)";
const ME: &str = "SELECT CAST(v AS TEXT) FROM users WHERE k = ?";
const SERVER: &str = "SELECT substr(k, 1, 20) FROM channels WHERE substr(k, 22) = ?";

#[derive(Clone, Debug, PartialEq, Eq, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
#[expect(clippy::struct_excessive_bools, reason = "one per switch of a keyword")]
pub struct Keyword {
    pub text: String,
    pub ignore_case: bool,
    pub whole_words: bool,
    pub ignore_bots: bool,
    pub only: Vec<u64>,
    pub not: Vec<u64>,
    pub only_wins: bool,
}

impl Default for Keyword {
    fn default() -> Self {
        Self {
            text: String::new(),
            ignore_case: false,
            whole_words: false,
            ignore_bots: true,
            only: Vec::new(),
            not: Vec::new(),
            only_wins: false,
        }
    }
}

struct Ready {
    keyword: Keyword,
    pattern: Option<Pattern>,
}

#[derive(Clone, Debug, PartialEq, Eq, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
pub struct Match {
    pub id: u64,
    pub channel: u64,
    pub server: Option<u64>,
    pub author: u64,
    pub name: String,
    pub avatar: Option<String>,
    pub said: String,
    pub word: String,
}

#[derive(sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct User {
    id: String,
    username: String,
    discriminator: String,
    global_name: Option<String>,
    avatar: Option<String>,
    avatar_decoration_data: Option<Frame>,
}

#[derive(sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Frame {
    asset: String,
    sku_id: String,
}

struct Mine {
    id: u64,
    user: String,
}

struct Fresh {
    account: u64,
    found: Match,
    told: bool,
}

pub struct Hooks {
    _incoming: Rc<incoming::Hooks>,
    _pages: Interceptor,
    _jump: Option<Switch>,
}

thread_local! {
    static READY: RefCell<Vec<Ready>> = const { RefCell::new(Vec::new()) };
    static MINE: RefCell<Option<Mine>> = const { RefCell::new(None) };
    static FRESH: RefCell<Vec<Fresh>> = const { RefCell::new(Vec::new()) };
    static SERVERS: RefCell<HashMap<u64, Option<u64>>> = RefCell::default();
    static SLOW: Cell<bool> = const { Cell::new(false) };
}

pub fn hooks(incoming: Rc<incoming::Hooks>) -> Hooks {
    prepare(stored());
    defer(Hook::Mine.into(), 0);
    matches::show_button();
    Hooks {
        _incoming: incoming,
        _jump: take("jump-links").ok(),
        _pages: intercept_responses(
            Hook::Page.into(),
            &Route {
                method: Some(Method::Get),
                endpoint: Api::Messages.into(),
            },
        ),
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        editor::close();
        READY.take();
        MINE.take();
        matches::hide_button();
    }
}

pub fn settings() -> Vec<Spec> {
    let button = |key: &str, title: &str, description: &str| Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Button(None),
    };
    vec![
        button(EDIT, "Keywords", "Add words and say where they count"),
        button(
            SHOW,
            "Matches",
            "The messages that had one of your keywords",
        ),
        Spec {
            key: BUTTON.to_owned(),
            title: "Button for the matches".to_owned(),
            description: Some("In the bar over the chat".to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: true,
                holds: None,
            }),
        },
        Spec {
            key: KEEP.to_owned(),
            title: "Matches to keep".to_owned(),
            description: Some(format!("The newest ones, {MOST_KEPT} at most")),
            kind: Kind::Number(50.0),
        },
    ]
}

fn most() -> usize {
    match setting(KEEP) {
        Value::Number(count) => (0..=MOST_KEPT)
            .rev()
            .find(|most| f64::from(*most) <= count)
            .map_or(0, usize::from),
        _ => DEFAULT_KEEP,
    }
}

pub fn stored() -> Vec<Keyword> {
    storage::get(KEPT)
        .and_then(|json| Vec::<Keyword>::parse(&json))
        .unwrap_or_default()
}

pub fn store(keywords: Vec<Keyword>) -> bool {
    let kept = storage::set(KEPT, &keywords.to_json())
        .inspect_err(|err| write(Level::Warn, &format!("saving the keywords: {err:?}")))
        .is_ok();
    prepare(keywords);
    kept
}

pub fn pattern(keyword: &Keyword) -> Result<Pattern, String> {
    if keyword.text.chars().count() > LONGEST {
        return Err(format!("longer than {LONGEST} characters"));
    }
    let text = &keyword.text;
    let words = if keyword.whole_words { WORDS } else { "" };
    let source = format!("{TYPED}{words}{text}");
    let flags = if keyword.ignore_case {
        PatternFlags::IGNORE_CASE
    } else {
        PatternFlags::empty()
    };
    let pattern = Pattern::parse(&source, flags)?;
    if pattern.find("").is_empty() {
        Ok(pattern)
    } else {
        Err("it would fit every message".to_owned())
    }
}

fn prepare(keywords: Vec<Keyword>) {
    SLOW.set(false);
    READY.set(
        keywords
            .into_iter()
            .take(MOST_KEYWORDS)
            .filter(|keyword| !keyword.text.is_empty())
            .map(|keyword| Ready {
                pattern: pattern(&keyword).ok(),
                keyword,
            })
            .collect(),
    );
}

fn texts(message: &Json) -> Vec<String> {
    let mut texts = Vec::new();
    let mut add = |json: &Json, keys: &[&str]| {
        let keys = keys.iter().map(|&key| key.to_owned()).collect::<Vec<_>>();
        texts.extend(
            json.fields(&keys)
                .into_iter()
                .flatten()
                .filter_map(|value| value.text())
                .filter(|text| !text.is_empty())
                .map(|text| clipped(&text, TEXT_MAX).to_owned()),
        );
    };
    add(message, &["content"]);
    let list = |json: &Json, key: &str| json.get(key).map_or_default(|list| list.items());
    for embed in list(message, "embeds") {
        add(&embed, &["description", "title"]);
        for field in list(&embed, "fields") {
            add(&field, &["value", "name"]);
        }
    }
    texts
}

pub fn hit(message: &Json, spot: &Spot, until: u64) -> Option<String> {
    READY.with_borrow(|ready| {
        let mut texts_of = None;
        for Ready { keyword, pattern } in ready {
            let places = Places {
                only: &keyword.only,
                not: &keyword.not,
                only_wins: keyword.only_wins,
                skip_bots: keyword.ignore_bots,
            };
            let Some(pattern) = pattern.as_ref().filter(|_| places.take(spot)) else {
                continue;
            };
            for text in texts_of.get_or_insert_with(|| texts(message)).iter() {
                if now() > until {
                    if !SLOW.replace(true) {
                        write(
                            Level::Warn,
                            "keywords: they take too long, so some were left out for a message",
                        );
                    }
                    return None;
                }
                let Some(found) = pattern.find(text).into_iter().next() else {
                    continue;
                };
                let whole = usize::try_from(found.whole.start)
                    .ok()
                    .zip(usize::try_from(found.whole.end).ok())
                    .and_then(|(start, end)| text.get(start..end))
                    .unwrap_or_default();
                return Some(whole.to_owned());
            }
        }
        None
    })
}

pub fn until() -> u64 {
    now().saturating_add(BUDGET_MS)
}

pub fn remember_me(id: u64, user: &Json) {
    MINE.set(Some(Mine {
        id,
        user: user.to_text(),
    }));
}

pub fn me(id: u64) -> Option<Json> {
    MINE.with_borrow(|mine| {
        let mine = mine.as_ref().filter(|mine| mine.id == id)?;
        Json::parse(&mine.user)
    })
}

pub fn forget_me() {
    MINE.take();
}

pub async fn learn_me() {
    let Some(id) = current_user() else {
        return;
    };
    let Ok(found) = sql(ME.to_owned(), vec![format!("{id:020}")]).await else {
        return;
    };
    let Some(Field::Text(user)) = found.rows.first().and_then(|row| row.first()) else {
        return;
    };
    let Some(user) = User::parse(user) else {
        return;
    };
    if current_user() == Some(id) && me(id).is_none() {
        MINE.set(Some(Mine {
            id,
            user: user.to_json(),
        }));
    }
}

pub fn found(account: u64, message: &Json, spot: &Spot, word: &str, told: bool) {
    let (Some(id), Some(author)) = (
        message.get("id").and_then(|id| id.unsigned()),
        message.get("author"),
    ) else {
        return;
    };
    let text = |json: &Json, key: &str| json.get(key)?.text().filter(|text| !text.is_empty());
    let said = texts(message).into_iter().next().unwrap_or_default();
    let found = Match {
        id,
        channel: spot.channel,
        server: spot.server,
        author: spot.author,
        name: text(&author, "global_name")
            .or_else(|| text(&author, "username"))
            .unwrap_or_else(|| "Someone".to_owned()),
        avatar: text(&author, "avatar"),
        said: clipped(&said, SAID_MAX).to_owned(),
        word: clipped(word, LONGEST).to_owned(),
    };
    let first = FRESH.with_borrow_mut(|fresh| {
        fresh.push(Fresh {
            account,
            found,
            told,
        });
        fresh.len() == 1
    });
    if first {
        defer(Hook::Found.into(), 0);
    }
}

fn key(account: u64) -> String {
    format!("{FOUND}{account}")
}

pub fn kept(account: u64) -> Vec<Match> {
    storage::get(&key(account))
        .and_then(|json| Vec::<Match>::parse(&json))
        .unwrap_or_default()
}

fn keep(account: u64, matches: &[Match]) {
    let result = if matches.is_empty() {
        storage::delete(&key(account));
        Ok(())
    } else {
        storage::set(&key(account), &matches.to_vec().to_json())
    };
    if let Err(err) = result {
        write(Level::Warn, &format!("saving the matches: {err:?}"));
    }
}

fn dropped(account: u64) -> Vec<u64> {
    storage::get(&format!("{DROPPED}{account}"))
        .and_then(|json| Vec::<u64>::parse(&json))
        .unwrap_or_default()
}

pub fn drop_matches(account: u64, gone: impl Fn(&Match) -> bool) {
    let (out, left) = kept(account)
        .into_iter()
        .partition::<Vec<_>, _>(|found| gone(found));
    keep(account, &left);
    let mut ids = dropped(account);
    ids.extend(out.iter().map(|found| found.id));
    let extra = ids.len().saturating_sub(usize::from(MOST_KEPT));
    ids.drain(..extra);
    let _ = storage::set(&format!("{DROPPED}{account}"), &ids.to_json());
}

pub async fn keep_fresh() {
    let fresh = FRESH.take();
    let most = most();
    let mut accounts = fresh.iter().map(|one| one.account).collect::<Vec<_>>();
    accounts.sort_unstable();
    accounts.dedup();
    for account in accounts {
        let mut list = kept(account);
        let dropped = dropped(account);
        for Fresh { found, told, .. } in fresh.iter().filter(|one| one.account == account) {
            if dropped.contains(&found.id) || list.iter().any(|known| known.id == found.id) {
                continue;
            }
            if !told {
                notify(
                    &format!("{} wrote \"{}\"", found.name, found.word),
                    Some(&found.said),
                    false,
                );
            }
            list.push(found.clone());
        }
        list.sort_unstable_by_key(|found| std::cmp::Reverse(found.id));
        list.truncate(most);
        keep(account, &list);
    }
    matches::refresh().await;
}

async fn server_of(channel: u64) -> Option<u64> {
    if let Some(known) = SERVERS.with_borrow(|servers| servers.get(&channel).copied()) {
        return known;
    }
    let found = sql(SERVER.to_owned(), vec![format!("{channel:020}")])
        .await
        .ok()?;
    let server = match found.rows.first()?.first()? {
        Field::Text(server) => server.parse().ok().filter(|&server| server != 0),
        _ => None,
    };
    SERVERS.with_borrow_mut(|servers| {
        if servers.len() >= CHANNELS_MAX {
            servers.clear();
        }
        servers.insert(channel, server);
    });
    server
}

pub async fn page(request: &Request, status: u16, body: &Body) {
    let (Some(account), Some(channel)) = (current_user(), request.channel) else {
        return;
    };
    if !(200..300).contains(&status) || READY.with_borrow(Vec::is_empty) {
        return;
    }
    let Some(page) = body.json().filter(|page| page.kind() == JsonKind::Array) else {
        return;
    };
    let server = server_of(channel).await;
    let until = now().saturating_add(PAGE_BUDGET_MS);
    for slice in page.items().chunks(PAGE_SLICE) {
        for message in slice {
            incoming::loaded(message, account, channel, server, until);
        }
        sleep(0).await;
    }
}
