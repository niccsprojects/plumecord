use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;

use exports::sunbird::plugin::ui_handler::Event;
use plumecord_sdk::{Account, Status, Switchboard, Unavailable};
use sunbird::plugin::discord::get as discord_get;
use sunbird::plugin::discord_write::authorize;
use sunbird::plugin::http::{FetchError, Method, Request, fetch};
use sunbird::plugin::json::Value as Json;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use sunbird::plugin::storage;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{
    Action as Row, Align, Button, ButtonStyle, Choice, Component, Image, Input, InputStyle,
    MenuTarget, MessageAction, Mounted, Node, ProfileTab, Space, Stack, Text, TextStyle,
    add_menu_action, add_profile_tab, choose, open_page, toast,
};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const API: &str = "https://manti.vendicated.dev/api/reviewdb";
const CLIENT_ID: u64 = 915_703_782_174_752_809;
const CLIENT_MOD: &str = "fairecord";
const PAGE_SIZE: u32 = 50;
const MAX_LENGTH: usize = 500;
const ERROR_COLOR: u32 = 0x00F2_3F42;
const WARNING_FLAG: u32 = 2;
const RELATIONSHIP_BLOCKED: u64 = 2;
const SYSTEM_REVIEW: u32 = 3;
const TAB: u32 = 1;
const SERVER_ROW: u32 = 2;
const FIRST_TAG: u32 = 0x1000;

const SHOW_WARNING: &str = "showWarning";
const HIDE_TIMESTAMPS: &str = "hideTimestamps";
const HIDE_BLOCKED: &str = "hideBlockedUsers";
const LOGIN: &str = "login";
const LOGOUT: &str = "logout";
const BLOCKS: &str = "blocks";

const SIGNED_OUT: &str = "Discord has not finished signing in";
const TURNED_OFF: &str = "Turn on ReviewDB first";

#[derive(sunbird_sdk::FromJson, Clone, Debug)]
struct Sender {
    #[json(rename = "discordID")]
    discord_id: String,
    username: String,
    #[json(rename = "profilePhoto")]
    profile_photo: Option<String>,
    #[json(default)]
    badges: Vec<Badge>,
}

#[derive(sunbird_sdk::FromJson, Clone, Debug)]
struct Badge {
    name: String,
}

#[derive(sunbird_sdk::FromJson, Clone, Debug)]
struct Review {
    id: u64,
    sender: Sender,
    comment: String,
    #[json(rename = "type", default)]
    kind: u32,
    #[json(default)]
    score: f64,
    timestamp: u64,
}

#[derive(sunbird_sdk::FromJson, Debug)]
struct ReviewsPage {
    reviews: Vec<Review>,
    #[json(rename = "reviewCount")]
    review_count: Option<u32>,
    #[json(rename = "hasNextPage")]
    has_next_page: Option<bool>,
}

#[derive(sunbird_sdk::FromJson, Default, Debug)]
struct RatingReply {
    #[json(default)]
    rating: Option<f64>,
}

#[derive(sunbird_sdk::FromJson, Default, Debug)]
struct VotesReply {
    #[json(default)]
    votes: Vec<Vote>,
}

#[derive(sunbird_sdk::FromJson, Debug)]
struct Vote {
    #[json(rename = "reviewID")]
    review_id_a: Option<u64>,
    #[json(rename = "reviewId")]
    review_id_b: Option<u64>,
    #[json(rename = "isUpvote")]
    is_upvote: bool,
}

#[derive(sunbird_sdk::FromJson, Default, Debug)]
struct Reply {
    #[json(default)]
    message: Option<String>,
}

#[derive(sunbird_sdk::FromJson, Default, Debug)]
struct BlocksReply {
    #[json(default)]
    users: Vec<Sender>,
}

#[derive(sunbird_sdk::ToJson)]
struct CommentBody {
    token: String,
    comment: String,
}

#[derive(sunbird_sdk::ToJson)]
struct VoteBody {
    token: String,
    #[json(rename = "isUpvote")]
    is_upvote: bool,
}

#[derive(sunbird_sdk::ToJson)]
struct TokenBody {
    token: String,
}

#[derive(sunbird_sdk::ToJson)]
struct ReviewIdBody {
    token: String,
    reviewid: u64,
}

#[derive(sunbird_sdk::ToJson)]
struct ActionBody {
    token: String,
    action: String,
    #[json(rename = "discordId")]
    discord_id: String,
}

#[derive(Clone)]
enum Press {
    Vote(u64, bool),
    Delete(u64),
    Report(u64),
    Block(String, String),
    Page(u32),
    Send,
    Login,
}

#[derive(Clone, Copy)]
enum Spot {
    Profile,
    Server,
}

struct View {
    target: u64,
    root: Node,
    _mounted: Mounted,
    children: Vec<Node>,
    draft: String,
    page: Option<ReviewsPage>,
    rating: Option<f64>,
    votes: Option<HashMap<u64, bool>>,
    offset: u32,
    notice: Option<String>,
    blocked: Option<HashSet<String>>,
}

struct Held {
    tab: ProfileTab,
    _row: Option<Row>,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static PRESSES: RefCell<HashMap<u32, Press>> = RefCell::new(HashMap::new());
    static NEXT_TAG: Cell<u32> = const { Cell::new(FIRST_TAG) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn on() -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::ReviewDB))
}

fn front() -> Option<u64> {
    match host::account() {
        Account::Front(user) => Some(user),
        Account::Unknown => None,
    }
}

fn flag(key: &str) -> bool {
    matches!(setting(key), Value::Switch(true))
}

fn token_key(account: u64) -> String {
    format!("token:{account}")
}

fn token(account: u64) -> Option<String> {
    storage::get(&token_key(account))
        .and_then(|json| String::parse(&json))
        .filter(|token| !token.is_empty())
}

fn next_tag() -> u32 {
    let tag = NEXT_TAG.get();
    NEXT_TAG.set(tag.wrapping_add(1).max(FIRST_TAG));
    tag
}

fn register(press: Press) -> u32 {
    let tag = next_tag();
    PRESSES.with_borrow_mut(|presses| presses.insert(tag, press));
    tag
}

fn forget_view() {
    GENERATION.set(GENERATION.get() + 1);
    VIEW.set(None);
    PRESSES.with_borrow_mut(HashMap::clear);
}

fn failure(err: FetchError) -> String {
    match err {
        FetchError::BadUrl => "bad-url".to_owned(),
        FetchError::Timeout => "timeout".to_owned(),
        FetchError::TooLarge => "too-large".to_owned(),
        FetchError::Network(reason) => reason,
    }
}

async fn call<T: FromJson>(
    account: u64,
    path: &str,
    method: Method,
    body: Option<String>,
) -> Result<T, String> {
    let mut headers = vec![("Accept".to_owned(), "application/json".to_owned())];
    if let Some(token) = token(account) {
        headers.push(("Authorization".to_owned(), token));
    }
    let response = fetch(Request {
        method,
        url: format!("{API}{path}"),
        headers,
        body: body.map(String::into_bytes),
    })
    .await
    .map_err(failure)?;
    let answered = || format!("ReviewDB answered {}", response.status);
    let value = Json::parse(&String::from_utf8_lossy(&response.body)).ok_or_else(answered)?;
    let success = value.get("success").and_then(|field| field.boolean());
    let message = value.get("message").and_then(|field| field.text());
    if success == Some(false) && message.as_deref() == Some("Invalid Token") {
        storage::delete(&token_key(account));
        return Err("Your ReviewDB login expired, log in again".to_owned());
    }
    if success == Some(false) || !(200..300).contains(&response.status) {
        return Err(message.unwrap_or_else(answered));
    }
    T::from_json(value).ok_or_else(answered)
}

async fn login() {
    let Some(account) = front() else {
        toast(SIGNED_OUT);
        return;
    };
    match sign_in(account).await {
        Ok(()) => {
            toast("Logged in to ReviewDB");
            reload().await;
        }
        Err(err) => toast(&err),
    }
}

async fn sign_in(account: u64) -> Result<(), String> {
    let redirect = format!("{API}/auth");
    let location = authorize(CLIENT_ID, redirect.clone(), vec!["identify".to_owned()]).await?;
    let failed = || "ReviewDB login failed".to_owned();
    if !location.starts_with(&format!("{redirect}?")) || front() != Some(account) {
        return Err(failed());
    }
    let response = fetch(Request {
        method: Method::Get,
        url: format!("{location}&returnType=json&clientMod={CLIENT_MOD}"),
        headers: vec![("Accept".to_owned(), "application/json".to_owned())],
        body: None,
    })
    .await
    .map_err(failure)?;
    let value = Json::parse(&String::from_utf8_lossy(&response.body)).ok_or_else(failed)?;
    let token = value
        .get("token")
        .and_then(|field| field.text())
        .filter(|token| !token.is_empty());
    let Some(token) =
        token.filter(|_| value.get("success").and_then(|field| field.boolean()) != Some(false))
    else {
        return Err(value
            .get("message")
            .and_then(|field| field.text())
            .unwrap_or_else(failed));
    };
    if front() != Some(account) {
        return Err(failed());
    }
    storage::set(&token_key(account), &token.to_json()).map_err(|_| failed())
}

async fn blocked_users() -> HashSet<String> {
    let Ok(response) = discord_get("/users/@me/relationships".to_owned()).await else {
        return HashSet::new();
    };
    Json::parse(&response.body)
        .map_or_else(Vec::new, |list| list.items())
        .into_iter()
        .filter(|item| {
            item.get("type").and_then(|kind| kind.unsigned()) == Some(RELATIONSHIP_BLOCKED)
        })
        .filter_map(|item| item.get("id").and_then(|id| id.text()))
        .collect()
}

type Loaded = (ReviewsPage, Option<f64>, Option<HashMap<u64, bool>>);

async fn load(account: u64, target: u64, offset: u32) -> Result<Loaded, String> {
    let flags = if flag(SHOW_WARNING) { 0 } else { WARNING_FLAG };
    let page: ReviewsPage = call(
        account,
        &format!("/users/{target}/reviews?flags={flags}&offset={offset}"),
        Method::Get,
        None,
    )
    .await?;
    let rating = call::<RatingReply>(
        account,
        &format!("/users/{target}/rating"),
        Method::Get,
        None,
    )
    .await
    .unwrap_or_default()
    .rating;
    if token(account).is_none() {
        return Ok((page, rating, None));
    }
    let votes = call::<VotesReply>(
        account,
        &format!("/users/{target}/reviews/votes"),
        Method::Get,
        None,
    )
    .await
    .inspect_err(|err| write(Level::Warn, &format!("ReviewDB votes: {err}")))
    .ok()
    .map(|reply| {
        reply
            .votes
            .into_iter()
            .filter_map(|vote| Some((vote.review_id_a.or(vote.review_id_b)?, vote.is_upvote)))
            .collect()
    });
    Ok((page, rating, votes))
}

async fn reload() {
    let Some((target, offset, known)) = VIEW.with_borrow(|view| {
        view.as_ref()
            .map(|view| (view.target, view.offset, view.blocked.is_some()))
    }) else {
        return;
    };
    let Some(account) = front() else {
        return;
    };
    let generation = GENERATION.get();
    let blocked = if flag(HIDE_BLOCKED) && !known {
        Some(blocked_users().await)
    } else {
        None
    };
    let loaded = load(account, target, offset).await;
    if GENERATION.get() != generation {
        return;
    }
    VIEW.with_borrow_mut(|view| {
        let Some(view) = view.as_mut() else {
            return;
        };
        if blocked.is_some() {
            view.blocked = blocked;
        }
        match loaded {
            Ok((page, rating, votes)) => {
                view.page = Some(page);
                view.rating = rating;
                view.votes = votes;
            }
            Err(err) => view.notice = Some(format!("Couldn't load reviews: {err}")),
        }
    });
    draw();
}

async fn open(target: u64, place: Spot) {
    if front().is_none() {
        toast(SIGNED_OUT);
        return;
    }
    forget_view();
    let shown = column().and_then(|root| {
        let loading = text("Loading…", TextStyle::Muted, None)?;
        root.insert(&loading, None);
        let mounted = match place {
            Spot::Profile => SWITCHBOARD
                .with_borrow(|switchboard| {
                    switchboard
                        .held(Toggle::ReviewDB)
                        .map(|held| held.tab.show(target, &root))
                })
                .ok_or_else(|| TURNED_OFF.to_owned())?,
            Spot::Server => open_page("Server reviews", &root),
        }
        .map_err(|err| err.name().to_owned())?;
        Ok(View {
            target,
            root,
            _mounted: mounted,
            children: vec![loading],
            draft: String::new(),
            page: None,
            rating: None,
            votes: None,
            offset: 0,
            notice: None,
            blocked: None,
        })
    });
    match shown {
        Ok(view) => VIEW.set(Some(view)),
        Err(err) => {
            write(Level::Warn, &format!("showing reviews: {err}"));
            return;
        }
    }
    reload().await;
}

fn make(tag: u32, component: &Component) -> Result<Node, String> {
    Node::create(tag, component).map_err(|err| err.name().to_owned())
}

fn text(value: &str, style: TextStyle, color: Option<u32>) -> Result<Node, String> {
    make(
        next_tag(),
        &Component::Text(Text {
            value: value.to_owned(),
            style,
            color,
        }),
    )
}

fn button(label: &str, style: ButtonStyle, active: bool, tag: u32) -> Result<Node, String> {
    make(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon: None,
            style,
            active,
            disabled: false,
        }),
    )
}

const fn stack() -> Stack {
    Stack {
        gap: Space::Sm,
        align: Align::Start,
        wrap: false,
    }
}

fn column() -> Result<Node, String> {
    make(next_tag(), &Component::Column(stack()))
}

fn row(children: &[Node]) -> Result<Node, String> {
    let row = make(next_tag(), &Component::Row(stack()))?;
    for child in children {
        row.insert(child, None);
    }
    Ok(row)
}

fn date(timestamp: u64) -> String {
    let ms = if timestamp > 100_000_000_000 {
        timestamp
    } else {
        timestamp * 1000
    };
    let z = ms / 86_400_000 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn discord_picture(url: &str) -> bool {
    [
        "https://cdn.discordapp.com/",
        "https://media.discordapp.net/",
    ]
    .iter()
    .any(|host| url.starts_with(host))
}

fn review_node(
    review: &Review,
    view: &View,
    me: Option<u64>,
    signed_in: bool,
) -> Result<Node, String> {
    let entry = column()?;
    let title = column()?;
    title.insert(
        &text(&review.sender.username, TextStyle::Label, None)?,
        None,
    );
    if !flag(HIDE_TIMESTAMPS) && review.timestamp != 0 {
        title.insert(
            &text(&date(review.timestamp), TextStyle::Muted, None)?,
            None,
        );
    }
    let mut top = Vec::new();
    if let Some(url) = review
        .sender
        .profile_photo
        .as_deref()
        .filter(|url| discord_picture(url))
    {
        top.push(make(
            next_tag(),
            &Component::Image(Image {
                url: url.to_owned(),
                width: 32,
                height: 32,
            }),
        )?);
    }
    top.push(title);
    entry.insert(&row(&top)?, None);
    if !review.comment.is_empty() {
        entry.insert(&text(&review.comment, TextStyle::Body, None)?, None);
    }
    if !review.sender.badges.is_empty() {
        let names = review
            .sender
            .badges
            .iter()
            .map(|badge| badge.name.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        entry.insert(&text(&names, TextStyle::Muted, None)?, None);
    }
    if !signed_in || review.id == 0 || review.kind == SYSTEM_REVIEW {
        return Ok(entry);
    }
    let vote = view
        .votes
        .as_ref()
        .and_then(|votes| votes.get(&review.id).copied());
    let up = button(
        "▲",
        ButtonStyle::Secondary,
        vote == Some(true),
        register(Press::Vote(review.id, true)),
    )?;
    let score = text(&review.score.to_string(), TextStyle::Muted, None)?;
    let down = button(
        "▼",
        ButtonStyle::Secondary,
        vote == Some(false),
        register(Press::Vote(review.id, false)),
    )?;
    entry.insert(&row(&[up, score, down])?, None);
    let actions = if me.is_some_and(|me| me.to_string() == review.sender.discord_id) {
        vec![button(
            "Delete review",
            ButtonStyle::Danger,
            false,
            register(Press::Delete(review.id)),
        )?]
    } else {
        vec![
            button(
                "Report review",
                ButtonStyle::Danger,
                false,
                register(Press::Report(review.id)),
            )?,
            button(
                &format!("Block {} on ReviewDB", review.sender.username),
                ButtonStyle::Danger,
                false,
                register(Press::Block(
                    review.sender.discord_id.clone(),
                    review.sender.username.clone(),
                )),
            )?,
        ]
    };
    entry.insert(&row(&actions)?, None);
    Ok(entry)
}

fn view_nodes(view: &View) -> Result<Vec<Node>, String> {
    let me = front();
    let signed_in = me.is_some_and(|account| token(account).is_some());
    let reviews = view
        .page
        .as_ref()
        .map_or(&[][..], |page| page.reviews.as_slice());
    let count = view
        .page
        .as_ref()
        .and_then(|page| page.review_count)
        .unwrap_or_else(|| u32::try_from(reviews.len()).unwrap_or(u32::MAX));
    let mut summary = format!("{count} review{}", if count == 1 { "" } else { "s" });
    if let Some(rating) = view.rating {
        summary = format!("{summary} · rating {rating}");
    }
    let mut nodes = vec![text(&summary, TextStyle::Muted, None)?];
    if let Some(notice) = &view.notice {
        nodes.push(text(notice, TextStyle::Muted, Some(ERROR_COLOR))?);
    }
    if signed_in {
        let tag = register(Press::Send);
        nodes.push(make(
            tag,
            &Component::Input(Input {
                initial: view.draft.clone(),
                placeholder: "Write a review".to_owned(),
                style: InputStyle::Plain,
                multiline: false,
            }),
        )?);
        nodes.push(button("Send", ButtonStyle::Primary, false, tag)?);
    } else {
        nodes.push(button(
            "Log in to ReviewDB with Discord",
            ButtonStyle::Primary,
            false,
            register(Press::Login),
        )?);
    }
    let shown = reviews
        .iter()
        .filter(|review| {
            !(flag(HIDE_BLOCKED)
                && view
                    .blocked
                    .as_ref()
                    .is_some_and(|blocked| blocked.contains(&review.sender.discord_id)))
        })
        .collect::<Vec<_>>();
    if view.page.is_some() && shown.is_empty() {
        nodes.push(text("No reviews yet.", TextStyle::Muted, None)?);
    }
    for review in shown {
        nodes.push(review_node(review, view, me, signed_in)?);
    }
    let mut pager = Vec::new();
    if view.offset > 0 {
        let tag = register(Press::Page(view.offset.saturating_sub(PAGE_SIZE)));
        pager.push(button("Previous", ButtonStyle::Secondary, false, tag)?);
    }
    if view
        .page
        .as_ref()
        .and_then(|page| page.has_next_page)
        .unwrap_or(false)
    {
        let tag = register(Press::Page(view.offset + PAGE_SIZE));
        pager.push(button("Next", ButtonStyle::Secondary, false, tag)?);
    }
    if !pager.is_empty() {
        nodes.push(row(&pager)?);
        nodes.push(text(
            &format!("Page {}", view.offset / PAGE_SIZE + 1),
            TextStyle::Muted,
            None,
        )?);
    }
    Ok(nodes)
}

fn draw() {
    PRESSES.with_borrow_mut(HashMap::clear);
    VIEW.with_borrow_mut(|view| {
        let Some(view) = view.as_mut() else {
            return;
        };
        match view_nodes(view) {
            Ok(nodes) => {
                for child in std::mem::take(&mut view.children) {
                    view.root.remove(&child);
                }
                for child in &nodes {
                    view.root.insert(child, None);
                }
                view.children = nodes;
            }
            Err(err) => write(Level::Warn, &format!("drawing reviews: {err}")),
        }
    });
}

fn signed_in_account() -> Option<(u64, String)> {
    let Some(account) = front() else {
        toast(SIGNED_OUT);
        return None;
    };
    let Some(token) = token(account) else {
        toast("Log in to ReviewDB first");
        return None;
    };
    Some((account, token))
}

async fn act(
    account: u64,
    reload_after: bool,
    work: impl Future<Output = Result<Option<String>, String>>,
) {
    if front() != Some(account) {
        return;
    }
    let generation = GENERATION.get();
    let result = work.await;
    if GENERATION.get() != generation {
        return;
    }
    match result {
        Ok(said) => {
            if let Some(said) = said {
                toast(&said);
            }
            VIEW.with_borrow_mut(|view| {
                if let Some(view) = view.as_mut() {
                    view.notice = None;
                }
            });
            if reload_after {
                reload().await;
            } else {
                draw();
            }
        }
        Err(err) => {
            VIEW.with_borrow_mut(|view| {
                if let Some(view) = view.as_mut() {
                    view.notice = Some(err);
                }
            });
            draw();
        }
    }
}

async fn submit() {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    let Some((target, draft)) = VIEW.with_borrow(|view| {
        view.as_ref()
            .map(|view| (view.target, view.draft.trim().to_owned()))
    }) else {
        return;
    };
    if draft.is_empty() || draft.chars().count() > MAX_LENGTH {
        toast(&format!("Reviews are 1 to {MAX_LENGTH} characters"));
        return;
    }
    let body = CommentBody {
        token,
        comment: draft.clone(),
    }
    .to_json();
    act(account, true, async move {
        let reply: Reply = call(
            account,
            &format!("/users/{target}/reviews"),
            Method::Put,
            Some(body),
        )
        .await?;
        VIEW.with_borrow_mut(|view| {
            if let Some(view) = view.as_mut().filter(|view| view.target == target) {
                if view.draft.trim() == draft {
                    view.draft.clear();
                }
                view.offset = 0;
            }
        });
        Ok(Some(
            reply.message.unwrap_or_else(|| "Review saved".to_owned()),
        ))
    })
    .await;
}

async fn vote(id: u64, up: bool) {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    let Some(current) = VIEW.with_borrow(|view| {
        view.as_ref()?
            .votes
            .as_ref()
            .map(|votes| votes.get(&id).copied())
    }) else {
        toast("Your ReviewDB votes haven't loaded yet");
        return;
    };
    act(account, true, async move {
        let path = format!("/reviews/{id}/vote");
        if current == Some(up) {
            call::<Reply>(
                account,
                &path,
                Method::Delete,
                Some(TokenBody { token }.to_json()),
            )
            .await?;
        } else {
            let body = VoteBody {
                token,
                is_upvote: up,
            }
            .to_json();
            call::<Reply>(account, &path, Method::Post, Some(body)).await?;
        }
        Ok(None)
    })
    .await;
}

async fn confirm(title: &str, message: &str, yes: &str) -> bool {
    let options = [yes, "Cancel"]
        .map(|label| Choice {
            label: label.to_owned(),
            icon: None,
            danger: false,
        })
        .to_vec();
    choose(Some(title.to_owned()), Some(message.to_owned()), options).await == Some(0)
}

async fn report(id: u64) {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    if !confirm(
        "Report review?",
        "Report this review to ReviewDB's moderators?",
        "Report",
    )
    .await
    {
        return;
    }
    act(account, false, async move {
        let body = ReviewIdBody {
            token,
            reviewid: id,
        }
        .to_json();
        let reply: Reply = call(account, "/reports", Method::Post, Some(body)).await?;
        Ok(Some(
            reply
                .message
                .unwrap_or_else(|| "Review reported".to_owned()),
        ))
    })
    .await;
}

async fn set_block(
    account: u64,
    token: String,
    discord_id: String,
    block: bool,
) -> Result<Option<String>, String> {
    let body = ActionBody {
        token,
        action: if block { "block" } else { "unblock" }.to_owned(),
        discord_id,
    }
    .to_json();
    let reply: Reply = call(account, "/blocks", Method::Patch, Some(body)).await?;
    Ok(Some(reply.message.unwrap_or_else(|| {
        if block { "Blocked" } else { "Unblocked" }.to_owned()
    })))
}

async fn block(discord_id: String, username: String) {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    if !confirm(
        &format!("Block {username}?"),
        "You won't see their reviews anymore.",
        "Block",
    )
    .await
    {
        return;
    }
    act(account, true, set_block(account, token, discord_id, true)).await;
}

async fn delete_review(id: u64) {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    if !confirm("Delete review?", "This cannot be undone.", "Delete").await {
        return;
    }
    act(account, true, async move {
        let body = ReviewIdBody {
            token,
            reviewid: id,
        }
        .to_json();
        let reply: Reply = call(account, "/users/0/reviews", Method::Delete, Some(body)).await?;
        Ok(Some(
            reply.message.unwrap_or_else(|| "Review deleted".to_owned()),
        ))
    })
    .await;
}

async fn show_blocks() {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    let users = match call::<BlocksReply>(account, "/blocks", Method::Get, None).await {
        Ok(reply) => reply.users,
        Err(err) => {
            toast(&err);
            return;
        }
    };
    if users.is_empty() {
        toast("You haven't blocked anyone on ReviewDB");
        return;
    }
    let options = users
        .iter()
        .map(|user| Choice {
            label: user.username.clone(),
            icon: None,
            danger: false,
        })
        .collect::<Vec<_>>();
    let picked = choose(Some("Tap someone to unblock".to_owned()), None, options).await;
    let Some(user) = picked.and_then(|index| users.get(usize::try_from(index).ok()?)) else {
        return;
    };
    if !confirm(
        &format!("Unblock {}?", user.username),
        "Their reviews show again.",
        "Unblock",
    )
    .await
    {
        return;
    }
    act(
        account,
        true,
        set_block(account, token, user.discord_id.clone(), false),
    )
    .await;
}

fn logout() {
    let Some(account) = front() else {
        toast(SIGNED_OUT);
        return;
    };
    storage::delete(&token_key(account));
    toast("Logged out of ReviewDB");
    VIEW.with_borrow_mut(|view| {
        if let Some(view) = view.as_mut() {
            view.votes = None;
        }
    });
    draw();
}

async fn press(tag: u32) {
    let Some(press) = PRESSES.with_borrow(|presses| presses.get(&tag).cloned()) else {
        return;
    };
    match press {
        Press::Vote(id, up) => vote(id, up).await,
        Press::Delete(id) => delete_review(id).await,
        Press::Report(id) => report(id).await,
        Press::Block(discord_id, username) => block(discord_id, username).await,
        Press::Page(offset) => {
            VIEW.with_borrow_mut(|view| {
                if let Some(view) = view.as_mut() {
                    view.offset = offset;
                }
            });
            reload().await;
        }
        Press::Send => submit().await,
        Press::Login => login().await,
    }
}

fn typed(tag: u32, text: String) {
    if PRESSES.with_borrow(|presses| matches!(presses.get(&tag), Some(Press::Send))) {
        VIEW.with_borrow_mut(|view| {
            if let Some(view) = view.as_mut() {
                view.draft = text;
            }
        });
    }
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::ReviewDB => {
            let tab = add_profile_tab(TAB, "Reviews", 0).map_err(|err| {
                Unavailable(format!(
                    "profiles have no room for a tab here ({})",
                    err.name()
                ))
            })?;
            let action = MessageAction {
                row: Choice {
                    label: "View Reviews".to_owned(),
                    icon: None,
                    danger: false,
                },
                priority: 0,
                conditional: false,
                children: Vec::new(),
            };
            let row = add_menu_action(SERVER_ROW, MenuTarget::Guild, &action)
                .inspect_err(|err| {
                    write(
                        Level::Warn,
                        &format!("server menu is unavailable ({})", err.name()),
                    );
                })
                .ok();
            Ok(Held { tab, _row: row })
        }
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !on() {
        forget_view();
    }
    status
}

fn switch(key: &str, title: &str, description: &str, default: bool) -> Spec {
    Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Switch(SwitchSpec {
            default,
            holds: None,
        }),
    }
}

fn press_spec(key: &str, title: &str, description: &str) -> Spec {
    Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Button(None),
    }
}

fn settings_page() -> Vec<Spec> {
    vec![
        switch(
            SHOW_WARNING,
            "Show ReviewDB's warning",
            "ReviewDB's reminder to be respectful above the reviews.",
            true,
        ),
        switch(
            HIDE_TIMESTAMPS,
            "Hide dates",
            "Leaves out when each review was written.",
            false,
        ),
        switch(
            HIDE_BLOCKED,
            "Hide reviews from people you blocked",
            "Reads who you blocked on Discord when you open reviews.",
            true,
        ),
        press_spec(
            LOGIN,
            "Log in to ReviewDB",
            "Opens Discord's own authorize screen. ReviewDB learns your Discord username, id and avatar. The login stays with the Discord account you use now.",
        ),
        press_spec(
            LOGOUT,
            "Log out of ReviewDB",
            "Forgets the ReviewDB login of the Discord account you use now.",
        ),
        press_spec(
            BLOCKS,
            "Blocked ReviewDB users",
            "Lists the people you blocked on ReviewDB, so you can unblock them.",
        ),
    ]
}

struct ProfilesFriends;

module! {
    impl Plugin for ProfilesFriends {
        async fn init() -> Result<(), String> {
            host::define(settings_page());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(key: String, _value: Value) {
            host::report(&sync());
            match key.as_str() {
                HIDE_TIMESTAMPS => draw(),
                SHOW_WARNING | HIDE_BLOCKED if on() => reload().await,
                _ => {}
            }
        }

        async fn setting_pressed(key: String) {
            if key == LOGOUT {
                logout();
                return;
            }
            if !on() {
                toast(TURNED_OFF);
                return;
            }
            match key.as_str() {
                LOGIN => login().await,
                BLOCKS => show_blocks().await,
                _ => {}
            }
        }

        async fn account_switched(_user: u64) {
            forget_view();
            host::report(&sync());
        }

        async fn ui_event(tag: u32, event: Event, _place: Place) {
            if !on() {
                return;
            }
            match event {
                Event::Opened(user) if tag == TAB => open(user, Spot::Profile).await,
                Event::Press => press(tag).await,
                Event::Input(text) => typed(tag, text),
                _ => {}
            }
        }

        async fn menu_action(tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
            if on() && tag == SERVER_ROW && target == MenuTarget::Guild {
                open(id, Spot::Server).await;
            }
        }
    }
}
