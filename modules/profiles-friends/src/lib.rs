mod card;
mod people;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;

use exports::sunbird::plugin::ui_handler::Event;
use plumecord_sdk::{Account, Relationship, Relationships, Status, Switchboard, Unavailable};
use sunbird::plugin::discord_write::authorize;
use sunbird::plugin::gateway::{Payload, Subscription};
use sunbird::plugin::host::current_user;
use sunbird::plugin::http::{FetchError, Method, Request, fetch};
use sunbird::plugin::json::Value as Json;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use sunbird::plugin::storage;
use sunbird::plugin::stores::{Cell as Field, sql};
use sunbird::plugin::tweaks::Held as Hold;
use sunbird::plugin::types::{Icon, Place};
use sunbird::plugin::ui::{
    Action as Row, Align, Badge as Pill, Button, ButtonStyle, Choice, Component, Image, Input,
    InputStyle, MenuTarget, MessageAction, Mounted, Node, ProfileTab, Rendered, Scroll, Space,
    Stack, Text, TextStyle, add_menu_action, add_profile_tab, choose, mount, open_page, open_url,
    toast,
};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::relationships!(crate::sunbird::plugin);
plumecord_sdk::group_chats!(crate::sunbird::plugin);

const API: &str = "https://manti.vendicated.dev/api/reviewdb";
const CLIENT_ID: u64 = 915_703_782_174_752_809;
const CLIENT_MOD: &str = "fairecord";
const PAGE_SIZE: u32 = 50;
const PAGES_SHOWN: u32 = 5;
const FOLDED: usize = 200;
const MAX_LENGTH: usize = 500;
const ERROR_COLOR: u32 = 0x00F2_3F42;
const LINK_COLOR: u32 = 0x0000_A8FC;
const POSITIVE_COLOR: u32 = 0x0023_A55A;
const AVATAR: u32 = 40;
const BADGE: u32 = 16;
const BADGE_HOST: &str = "https://badges.vencord.dev/";
const UP_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none"><path d="M3 7.5 6 4.5l3 3" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"/></svg>"#;
const DOWN_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none"><path d="M3 4.5 6 7.5l3-3" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"/></svg>"#;
const REPORT_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 2h2.5v20H4zM8 3h13l-3.5 5.5L21 14H8z"/></svg>"#;
const BLOCK_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zM6.2 7.9A7.2 7.2 0 0 0 16.1 17.8zM7.9 6.2l9.9 9.9A7.2 7.2 0 0 0 7.9 6.2z"/></svg>"#;
const DELETE_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 2h6l1 2h5v2.5H3V4h5zM5 8.5h14L18 22H6z"/></svg>"#;
const LIST_HEIGHT: u32 = 420;
const USER_NAME: &str = "SELECT json_extract(CAST(v AS TEXT), '$.username') FROM users WHERE k = ?";
const SERVER_NAME: &str =
    "SELECT json_extract(CAST(v AS TEXT), '$.properties.name') FROM guilds WHERE k = ?";
const DEFAULT_AVATARS: u64 = 6;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WARNING_FLAG: u32 = 2;
const SYSTEM_REVIEW: u32 = 3;
const TAB: u32 = 1;
const SERVER_ROW: u32 = 2;
const USER_ROW: u32 = 3;
const PEOPLE: u32 = 4;
const GROUPS_ROW: u32 = 5;
const REVIEWS_CARD: u32 = 6;
const GROUPS_CARD: u32 = 7;
const GROUPS_TAB: u32 = 8;
const USER_REVIEWS: &str = "User Reviews";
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
    icon: Option<String>,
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
    #[json(rename = "hasOptedOut", default)]
    opted_out: bool,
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
    Person(String),
    More(u64),
    Send,
    Login,
}

#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Profile,
    Person,
    Server,
}

struct View {
    target: u64,
    name: Option<String>,
    server: bool,
    root: Node,
    _mounted: Mounted,
    children: Vec<Node>,
    draft: String,
    page: Option<ReviewsPage>,
    votes: Option<HashMap<u64, bool>>,
    voting: bool,
    unfolded: HashSet<u64>,
    offset: u32,
    notice: Option<String>,
}

struct Reviews {
    tab: ProfileTab,
    _row: Option<Row>,
    _person: Option<Row>,
    _people: Vec<Subscription>,
    links: Option<Hold>,
}

#[expect(
    dead_code,
    reason = "each hook is held for as long as its toggle is on"
)]
enum GroupsPlace {
    Card(ProfileTab),
    Row(Row),
}

#[expect(
    dead_code,
    reason = "each hook is held for as long as its toggle is on"
)]
enum Held {
    Reviews(Reviews),
    Groups(GroupsPlace, Hold),
    Implicit(Hold),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static PRESSES: RefCell<HashMap<u32, Press>> = RefCell::new(HashMap::new());
    static NEXT_TAG: Cell<u32> = const { Cell::new(FIRST_TAG) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    static KNOWN: RefCell<Relationships> = const { RefCell::new(Relationships::new()) };
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn on() -> bool {
    is_on(Toggle::ReviewDB)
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
    account: Option<u64>,
    path: &str,
    method: Method,
    body: Option<String>,
) -> Result<T, String> {
    let mut headers = vec![("Accept".to_owned(), "application/json".to_owned())];
    if let Some(token) = account.and_then(token) {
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
        if let Some(account) = account {
            storage::delete(&token_key(account));
        }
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

type Loaded = (ReviewsPage, Option<HashMap<u64, bool>>);

async fn fetch_page(account: Option<u64>, target: u64, query: &str) -> Result<ReviewsPage, String> {
    let flags = if flag(SHOW_WARNING) { 0 } else { WARNING_FLAG };
    call(
        account,
        &format!("/users/{target}/reviews?flags={flags}{query}"),
        Method::Get,
        None,
    )
    .await
}

fn card_of(page: &ReviewsPage) -> card::Card {
    let faces = page
        .reviews
        .iter()
        .filter(|review| review.id != 0)
        .map(|review| picture_of(&review.sender))
        .collect::<Vec<_>>();
    let words = if page.opted_out {
        Some("User opted out")
    } else if faces.is_empty() {
        Some("No reviews yet")
    } else {
        None
    };
    card::Card {
        faces: if words.is_none() { faces } else { Vec::new() },
        count: page.review_count.unwrap_or_default() as usize,
        words,
        off: page.opted_out,
        ..card::Card::default()
    }
}

async fn load(account: Option<u64>, target: u64, offset: u32) -> Result<Loaded, String> {
    let page = fetch_page(account, target, &format!("&offset={offset}")).await?;
    if offset == 0 {
        card::learn(REVIEWS_CARD, target, Ok(card_of(&page)));
    }
    if account.and_then(token).is_none() {
        return Ok((page, None));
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
    Ok((page, votes))
}

async fn reload() {
    let Some((target, offset)) =
        VIEW.with_borrow(|view| view.as_ref().map(|view| (view.target, view.offset)))
    else {
        return;
    };
    let account = front();
    let generation = GENERATION.get();
    if flag(HIDE_BLOCKED)
        && !KNOWN.with_borrow(|known| known.knows(current_user()))
        && let Err(err) = relationships::load(&KNOWN).await
    {
        write(
            Level::Warn,
            &format!("reading who is blocked on Discord: {err}"),
        );
    }
    let loaded = load(account, target, offset).await;
    if GENERATION.get() != generation {
        return;
    }
    VIEW.with_borrow_mut(|view| {
        let Some(view) = view.as_mut() else {
            return;
        };
        match loaded {
            Ok((page, votes)) => {
                view.page = Some(page);
                view.votes = votes;
            }
            Err(err) => view.notice = Some(format!("Couldn't load reviews: {err}")),
        }
    });
    draw();
}

async fn name_of(target: u64, server: bool) -> Option<String> {
    let query = if server { SERVER_NAME } else { USER_NAME };
    let found = sql(query.to_owned(), vec![format!("{target:020}")])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("whose reviews these are: {err}")))
        .ok()?;
    match found.rows.first()?.first()? {
        Field::Text(name) if !name.is_empty() => Some(name.clone()),
        _ => None,
    }
}

fn title(name: Option<&str>, server: bool, count: u32) -> String {
    let whose = match name {
        Some(name) => format!("{name}'s Reviews"),
        None if server => "Server Reviews".to_owned(),
        None => "Reviews".to_owned(),
    };
    match count {
        0 => whose,
        1 => format!("{whose} (1 Review)"),
        _ => format!("{whose} ({count} Reviews)"),
    }
}

async fn open(target: u64, place: Spot) {
    forget_view();
    let generation = GENERATION.get();
    let server = place == Spot::Server;
    let name = name_of(target, server).await;
    if GENERATION.get() != generation {
        return;
    }
    let titled = title(name.as_deref(), server, 0);
    let shown = column(Space::Md, Align::Stretch).and_then(|root| {
        let loading = text("Loading…", TextStyle::Muted, None)?;
        root.insert(&loading, None);
        let mounted = match place {
            Spot::Profile => SWITCHBOARD
                .with_borrow(|switchboard| {
                    switchboard
                        .held(Toggle::ReviewDB)
                        .and_then(|held| match held {
                            Held::Reviews(reviews) => Some(reviews.tab.show(target, &root)),
                            Held::Groups(..) | Held::Implicit(_) => None,
                        })
                })
                .ok_or_else(|| TURNED_OFF.to_owned())?,
            Spot::Person | Spot::Server => open_page(&titled, &root),
        }
        .map_err(|err| err.name().to_owned())?;
        Ok(View {
            target,
            name,
            server,
            root,
            _mounted: mounted,
            children: vec![loading],
            draft: String::new(),
            page: None,
            votes: None,
            voting: false,
            unfolded: HashSet::new(),
            offset: 0,
            notice: None,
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

fn pressed_text(value: &str, color: Option<u32>, press: Press) -> Result<Node, String> {
    make(
        register(press),
        &Component::Text(Text {
            value: value.to_owned(),
            style: TextStyle::Body,
            color,
        }),
    )
    .map(|node| hint(node, &["press"]))
}

fn hint(node: Node, names: &[&str]) -> Node {
    for name in names {
        let _ = mount(&format!("hint:{name}"), &node);
    }
    node
}

fn glyph(
    label: &str,
    svg: &str,
    style: ButtonStyle,
    tint: Option<&str>,
    tag: u32,
) -> Result<Node, String> {
    let node = make(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon: Some(Icon::Svg(svg.to_owned())),
            style,
            active: tint.is_some() && style != ButtonStyle::Danger,
            disabled: false,
        }),
    )?;
    Ok(hint(hint(node, &["icon"]), tint.as_slice()))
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

fn column(gap: Space, align: Align) -> Result<Node, String> {
    make(
        next_tag(),
        &Component::Column(Stack {
            gap,
            align,
            wrap: false,
        }),
    )
}

fn row(gap: Space, wrap: bool, children: &[Node]) -> Result<Node, String> {
    let row = make(
        next_tag(),
        &Component::Row(Stack {
            gap,
            align: Align::Center,
            wrap,
        }),
    )?;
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
    let name = usize::try_from(month - 1)
        .ok()
        .and_then(|index| MONTHS.get(index))
        .copied()
        .unwrap_or_default();
    format!("{day} {name} {year}")
}

fn discord_picture(url: &str) -> bool {
    [
        "https://cdn.discordapp.com/",
        "https://media.discordapp.net/",
    ]
    .iter()
    .any(|host| url.starts_with(host))
}

fn picture_of(sender: &Sender) -> String {
    sender
        .profile_photo
        .as_deref()
        .filter(|url| discord_picture(url))
        .map_or_else(
            || {
                let id = sender.discord_id.parse::<u64>().unwrap_or_default();
                format!(
                    "https://cdn.discordapp.com/embed/avatars/{}.png",
                    (id >> 22) % DEFAULT_AVATARS
                )
            },
            str::to_owned,
        )
}

fn avatar(sender: &Sender) -> Result<Node, String> {
    make(
        register(Press::Person(sender.discord_id.clone())),
        &Component::Image(Image {
            url: picture_of(sender),
            width: AVATAR,
            height: AVATAR,
        }),
    )
    .map(|node| hint(node, &["round", "press"]))
}

fn badge(badge: &Badge) -> Result<Node, String> {
    let Some(url) = badge
        .icon
        .as_deref()
        .filter(|url| discord_picture(url) || url.starts_with(BADGE_HOST))
    else {
        return tag(&badge.name);
    };
    make(
        next_tag(),
        &Component::Image(Image {
            url: url.to_owned(),
            width: BADGE,
            height: BADGE,
        }),
    )
    .or_else(|_| tag(&badge.name))
}

fn tag(name: &str) -> Result<Node, String> {
    Node::create_badge(
        next_tag(),
        &Pill {
            text: name.to_owned(),
            color: None,
        },
    )
    .or_else(|_| text(name, TextStyle::Label, None))
}

fn actions(review: &Review, on_me: bool, by_me: bool) -> Result<Node, String> {
    let mut bar = Vec::new();
    if !by_me {
        bar.push(glyph(
            "Report",
            REPORT_ICON,
            ButtonStyle::Secondary,
            None,
            register(Press::Report(review.id)),
        )?);
    }
    if on_me && !by_me {
        bar.push(glyph(
            "Block",
            BLOCK_ICON,
            ButtonStyle::Secondary,
            None,
            register(Press::Block(
                review.sender.discord_id.clone(),
                review.sender.username.clone(),
            )),
        )?);
    }
    if on_me || by_me {
        bar.push(glyph(
            "Delete",
            DELETE_ICON,
            ButtonStyle::Danger,
            Some("danger"),
            register(Press::Delete(review.id)),
        )?);
    }
    row(Space::None, false, &bar).map(|bar| hint(bar, &["hover"]))
}

fn votes(review: &Review, vote: Option<bool>) -> Result<Node, String> {
    let color = if review.score > 0.0 {
        Some(POSITIVE_COLOR)
    } else if review.score < 0.0 {
        Some(ERROR_COLOR)
    } else {
        None
    };
    let score = text(&review.score.to_string(), TextStyle::Muted, color)?;
    let arrow = |label, svg, up| {
        let tint = if up { "positive" } else { "danger" };
        glyph(
            label,
            svg,
            ButtonStyle::Secondary,
            (vote == Some(up)).then_some(tint),
            register(Press::Vote(review.id, up)),
        )
        .map(|node| hint(node, &["small"]))
    };
    let arrows = [arrow("▲", UP_ICON, true)?, arrow("▼", DOWN_ICON, false)?];
    let up_down = make(
        next_tag(),
        &Component::Column(Stack {
            gap: Space::None,
            align: Align::Center,
            wrap: false,
        }),
    )
    .map(|node| hint(node, &["small"]))?;
    for arrow in &arrows {
        up_down.insert(arrow, None);
    }
    row(Space::Xs, false, &[hint(score, &["message-name"]), up_down])
}

fn folded(comment: &str) -> Option<String> {
    let (cut, _) = comment.char_indices().nth(FOLDED)?;
    Some(format!("{}...", &comment[..cut]))
}

fn review_node(review: &Review, view: &View, me: Option<u64>) -> Result<Node, String> {
    let system = review.kind == SYSTEM_REVIEW;
    let me_id = me.map(|me| me.to_string());
    let by_me = me_id.as_deref() == Some(review.sender.discord_id.as_str());
    let name = pressed_text(
        &review.sender.username,
        None,
        Press::Person(review.sender.discord_id.clone()),
    )?;
    let mut named = vec![hint(name, &["message-name"])];
    if system {
        named.push(tag("System")?);
    }
    for shown in &review.sender.badges {
        named.push(badge(shown)?);
    }
    let mut title = vec![row(Space::Xs, false, &named)?];
    if !flag(HIDE_TIMESTAMPS) && !system && review.timestamp != 0 {
        let when = text(&date(review.timestamp), TextStyle::Label, None)?;
        title.push(hint(when, &["message-time"]));
    }
    let said = column(Space::None, Align::Start)?;
    said.insert(&row(Space::Sm, true, &title)?, None);
    if !review.comment.is_empty() {
        let short = folded(&review.comment).filter(|_| !view.unfolded.contains(&review.id));
        let comment = text(
            short.as_deref().unwrap_or(&review.comment),
            TextStyle::Body,
            None,
        )?;
        said.insert(&hint(comment, &["message-body"]), None);
        if short.is_some() {
            let more = pressed_text("Read more", Some(LINK_COLOR), Press::More(review.id))?;
            said.insert(&more, None);
        }
    }
    let entry = make(
        next_tag(),
        &Component::Row(Stack {
            gap: Space::Lg,
            align: Align::Start,
            wrap: false,
        }),
    )
    .map(|node| hint(node, &["message"]))?;
    entry.insert(&avatar(&review.sender)?, None);
    entry.insert(&said, None);
    if review.id == 0 {
        return Ok(entry);
    }
    let left = column(Space::None, Align::Stretch)?;
    left.insert(&entry, None);
    left.insert(&actions(review, me == Some(view.target), by_me)?, None);
    let vote = view
        .votes
        .as_ref()
        .and_then(|votes| votes.get(&review.id).copied());
    row(Space::Md, false, &[left, votes(review, vote)?])
}

fn page_numbers(current: u32, last: u32) -> std::ops::RangeInclusive<u32> {
    let first = current
        .saturating_sub(PAGES_SHOWN / 2)
        .min((last + 1).saturating_sub(PAGES_SHOWN))
        .max(1);
    first..=last.min(first + PAGES_SHOWN - 1)
}

fn pager(view: &View, count: u32) -> Result<Option<Node>, String> {
    let current = view.offset / PAGE_SIZE + 1;
    let more = view
        .page
        .as_ref()
        .and_then(|page| page.has_next_page)
        .unwrap_or(false);
    let last = if count == 0 {
        current + u32::from(more)
    } else {
        count.div_ceil(PAGE_SIZE).max(current)
    };
    if last == 1 {
        return Ok(None);
    }
    let step = |label: &str, page: u32, active: bool, disabled: bool| {
        make(
            register(Press::Page((page - 1) * PAGE_SIZE)),
            &Component::Button(Button {
                label: label.to_owned(),
                icon: None,
                style: ButtonStyle::Secondary,
                active,
                disabled,
            }),
        )
    };
    let mut nodes = vec![step("Back", current.max(2) - 1, false, current == 1)?];
    for page in page_numbers(current, last) {
        nodes.push(step(&page.to_string(), page, page == current, false)?);
    }
    nodes.push(step("Next", current + 1, false, current == last)?);
    let bar = hint(column(Space::None, Align::Center)?, &["center"]);
    bar.insert(&row(Space::Xs, false, &nodes)?, None);
    Ok(Some(bar))
}

fn composer(view: &View, mine: bool, signed_in: bool) -> Result<Node, String> {
    if !signed_in {
        let login = button(
            "Log in to ReviewDB with Discord",
            ButtonStyle::Primary,
            false,
            register(Press::Login),
        )?;
        return row(Space::Sm, false, &[login]);
    }
    let whom = match &view.name {
        Some(name) => format!(" @{name}"),
        None if view.server => " this server".to_owned(),
        None => " this user".to_owned(),
    };
    make(
        register(Press::Send),
        &Component::Input(Input {
            initial: view.draft.clone(),
            placeholder: if mine {
                format!("Update review for{whom}")
            } else {
                format!("Review{whom}")
            },
            style: InputStyle::Plain,
            multiline: false,
        }),
    )
    .map(|node| hint(node, &["submit"]))
}

fn is_blocked(author: &str) -> bool {
    author.parse().is_ok_and(|author| {
        KNOWN.with_borrow(|known| known.get(author).is_some_and(Relationship::blocked))
    })
}

fn view_nodes(view: &View) -> Result<Vec<Node>, String> {
    let me = front();
    let signed_in = me.is_some_and(|account| token(account).is_some());
    let hide_blocked = flag(HIDE_BLOCKED);
    let (notices, reviews): (Vec<&Review>, Vec<&Review>) = view
        .page
        .iter()
        .flat_map(|page| &page.reviews)
        .filter(|review| !(hide_blocked && is_blocked(&review.sender.discord_id)))
        .partition(|review| review.kind == SYSTEM_REVIEW);
    let count = view
        .page
        .as_ref()
        .and_then(|page| page.review_count)
        .unwrap_or_default();
    let my_id = me.map(|me| me.to_string());
    let (mine, others): (Vec<&Review>, Vec<&Review>) = reviews
        .iter()
        .partition(|review| my_id.as_deref() == Some(review.sender.discord_id.as_str()));
    let mut nodes = Vec::new();
    if view.page.is_some() {
        let list = if notices.is_empty() && reviews.is_empty() {
            let place = if view.server { "server" } else { "user" };
            let empty = hint(column(Space::None, Align::Center)?, &["center"]);
            let said = text(
                &format!("Looks like nobody reviewed this {place} yet. You could be the first!"),
                TextStyle::Muted,
                None,
            )?;
            empty.insert(&hint(said, &["text-sm", "bold"]), None);
            empty
        } else {
            let list = column(Space::None, Align::Stretch)?;
            for review in notices.iter().chain(&others) {
                list.insert(&review_node(review, view, me)?, None);
            }
            list
        };
        let scroll = make(
            next_tag(),
            &Component::Scroll(Scroll {
                max_height: Some(LIST_HEIGHT),
                columns: 1,
            }),
        )
        .map(|node| hint(node, &["list"]))?;
        scroll.insert(&list, None);
        nodes.push(scroll);
    }
    nodes.push(make(next_tag(), &Component::Divider)?);
    for review in &mine {
        nodes.push(review_node(review, view, me)?);
    }
    if let Some(notice) = &view.notice {
        nodes.push(text(notice, TextStyle::Muted, Some(ERROR_COLOR))?);
    }
    nodes.push(composer(view, !mine.is_empty(), signed_in)?);
    nodes.extend(pager(view, count)?);
    let _ = mount(
        &format!("title:{}", title(view.name.as_deref(), view.server, count)),
        &view.root,
    );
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
            Some(account),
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

const fn weight(vote: Option<bool>) -> f64 {
    match vote {
        Some(true) => 1.0,
        Some(false) => -1.0,
        None => 0.0,
    }
}

async fn vote(id: u64, up: bool) {
    let Some((account, token)) = signed_in_account() else {
        return;
    };
    let my_id = account.to_string();
    let by_me = VIEW.with_borrow(|view| {
        view.iter()
            .flat_map(|view| &view.page)
            .flat_map(|page| &page.reviews)
            .any(|review| review.id == id && review.sender.discord_id == my_id)
    });
    if by_me {
        toast("You cannot vote on your own review.");
        return;
    }
    let Some(current) = VIEW.with_borrow(|view| {
        view.as_ref()?
            .votes
            .as_ref()
            .map(|votes| votes.get(&id).copied())
    }) else {
        toast("Your ReviewDB votes haven't loaded yet");
        return;
    };
    let busy = VIEW.with_borrow_mut(|view| {
        view.as_mut()
            .is_none_or(|view| std::mem::replace(&mut view.voting, true))
    });
    if busy {
        return;
    }
    let next = (current != Some(up)).then_some(up);
    act(account, false, async move {
        let path = format!("/reviews/{id}/vote");
        let (method, body) = match next {
            Some(up) => (
                Method::Post,
                VoteBody {
                    token,
                    is_upvote: up,
                }
                .to_json(),
            ),
            None => (Method::Delete, TokenBody { token }.to_json()),
        };
        let voted = call::<Reply>(Some(account), &path, method, Some(body)).await;
        VIEW.with_borrow_mut(|view| {
            let Some(view) = view.as_mut() else {
                return;
            };
            view.voting = false;
            if voted.is_err() {
                return;
            }
            let shown = view
                .page
                .iter_mut()
                .flat_map(|page| &mut page.reviews)
                .find(|review| review.id == id);
            if let Some(review) = shown {
                review.score += weight(next) - weight(current);
            }
            if let Some(votes) = &mut view.votes {
                match next {
                    Some(up) => votes.insert(id, up),
                    None => votes.remove(&id),
                };
            }
        });
        voted.map(|_| None)
    })
    .await;
}

fn open_person(id: &str) {
    let can = SWITCHBOARD.with_borrow(|switchboard| {
        matches!(
            switchboard.held(Toggle::ReviewDB),
            Some(Held::Reviews(Reviews { links: Some(_), .. }))
        )
    });
    if !can {
        toast("Profiles can't be opened from here in this Discord build");
    } else if id.parse::<u64>().is_ok_and(|id| id != 0) {
        let _ = open_url(&format!("https://discord.com/users/{id}"));
    }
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
        "Are you sure?",
        "Do you really want to report this review?",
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
        let reply: Reply = call(Some(account), "/reports", Method::Post, Some(body)).await?;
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
    let reply: Reply = call(Some(account), "/blocks", Method::Patch, Some(body)).await?;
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
        "They can't leave further reviews on your profile. You can unblock people in ReviewDB's settings.",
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
    if !confirm(
        "Are you sure?",
        "Do you really want to delete this review?",
        "Delete",
    )
    .await
    {
        return;
    }
    act(account, true, async move {
        let body = ReviewIdBody {
            token,
            reviewid: id,
        }
        .to_json();
        let reply: Reply = call(
            Some(account),
            "/users/0/reviews",
            Method::Delete,
            Some(body),
        )
        .await?;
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
    let users = match call::<BlocksReply>(Some(account), "/blocks", Method::Get, None).await {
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
        Press::Person(id) => open_person(&id),
        Press::More(id) => {
            VIEW.with_borrow_mut(|view| {
                if let Some(view) = view.as_mut() {
                    view.unfolded.insert(id);
                }
            });
            draw();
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
            if let Err(err) = card::show(REVIEWS_CARD, USER_REVIEWS) {
                write(Level::Warn, &err);
            }
            let tab = add_profile_tab(TAB, USER_REVIEWS, 0).map_err(|err| {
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
            let person = add_menu_action(USER_ROW, MenuTarget::User, &action)
                .inspect_err(|err| {
                    write(
                        Level::Warn,
                        &format!("person menu is unavailable ({})", err.name()),
                    );
                })
                .ok();
            KNOWN.set(Relationships::new());
            let people = relationships::follow(PEOPLE)
                .inspect_err(|err| {
                    write(
                        Level::Warn,
                        &format!("blocks made later are missed ({})", err.name()),
                    );
                })
                .unwrap_or_default();
            Ok(Held::Reviews(Reviews {
                tab,
                _row: row,
                _person: person,
                _people: people,
                links: people::jumps()
                    .inspect_err(|err| write(Level::Warn, err))
                    .ok(),
            }))
        }
        Toggle::MutualGroupDMs => {
            let jumps = people::jumps().map_err(Unavailable)?;
            let place = card::show(GROUPS_CARD, people::MUTUAL_GROUPS)
                .and_then(|()| {
                    add_profile_tab(GROUPS_TAB, people::MUTUAL_GROUPS, 0)
                        .map(GroupsPlace::Card)
                        .map_err(|err| err.name().to_owned())
                })
                .or_else(|err| {
                    write(Level::Warn, &err);
                    people::groups_row(GROUPS_ROW).map(GroupsPlace::Row)
                })
                .map_err(Unavailable)?;
            Ok(Held::Groups(place, jumps))
        }
        Toggle::ImplicitRelationships => people::jumps().map(Held::Implicit).map_err(Unavailable),
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !on() {
        forget_view();
        card::hide(REVIEWS_CARD);
    }
    if !is_on(Toggle::MutualGroupDMs) {
        card::hide(GROUPS_CARD);
    }
    if !is_on(Toggle::MutualGroupDMs) && !is_on(Toggle::ImplicitRelationships) {
        people::close();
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
            "Its reminder to be respectful, above the reviews",
            true,
        ),
        switch(
            HIDE_TIMESTAMPS,
            "Hide dates",
            "No dates next to reviews",
            false,
        ),
        switch(
            HIDE_BLOCKED,
            "Hide reviews from people you blocked",
            "Uses the list of blocked people Discord keeps on your PC",
            true,
        ),
        press_spec(
            LOGIN,
            "Log in to ReviewDB",
            "ReviewDB learns your Discord username, ID and avatar",
        ),
        press_spec(
            LOGOUT,
            "Log out of ReviewDB",
            "Forgets the login of the Discord account you use now",
        ),
        press_spec(
            BLOCKS,
            "Blocked ReviewDB users",
            "People you blocked on ReviewDB, to unblock them",
        ),
    ]
}

struct ProfilesFriends;

module! {
    impl Plugin for ProfilesFriends {
        async fn init() -> Result<(), String> {
            let mut settings = settings_page();
            settings.extend(people::settings());
            host::define(settings);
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
            if key == people::SHOW {
                if is_on(Toggle::ImplicitRelationships) {
                    people::show_implicit().await;
                } else {
                    toast("Turn on ImplicitRelationships first");
                }
                return;
            }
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
            people::close();
            card::forget();
            host::report(&sync());
        }

        async fn gateway_event(tag: u32, payload: &Payload) {
            if tag == PEOPLE {
                relationships::take(&KNOWN, payload);
                if let Err(err) = relationships::settle(&KNOWN).await {
                    write(
                        Level::Warn,
                        &format!("reading who is blocked on Discord: {err}"),
                    );
                }
            }
        }

        async fn ui_event(tag: u32, event: Event, _place: Place) {
            if people::event(tag, &event) {
                return;
            }
            if tag == GROUPS_TAB {
                if let Event::Opened(user) = event {
                    people::show_groups(user).await;
                }
                return;
            }
            if !on() {
                return;
            }
            match event {
                Event::Opened(user) if tag == TAB => open(user, Spot::Profile).await,
                Event::Press => press(tag).await,
                Event::Input(text) => typed(tag, text),
                Event::Submit(text) => {
                    typed(tag, text);
                    press(tag).await;
                }
                _ => {}
            }
        }

        fn render(tag: u32, id: u64) -> Option<Rendered> {
            if tag == GROUPS_CARD && !people::groups_shown(id) {
                return None;
            }
            card::render(tag, id)
        }

        async fn deferred(tag: u32, id: u64) {
            let card = match tag {
                REVIEWS_CARD => fetch_page(None, id, "&limit=4")
                    .await
                    .map(|page| card_of(&page)),
                GROUPS_CARD => people::groups_card(id).await,
                _ => return,
            };
            card::learn(tag, id, card);
        }

        fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
            tag != GROUPS_ROW || people::groups_shown(id)
        }

        async fn menu_action(tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
            if tag == GROUPS_ROW {
                if is_on(Toggle::MutualGroupDMs) {
                    people::show_groups(id).await;
                }
                return;
            }
            if !on() {
                return;
            }
            match (tag, target) {
                (SERVER_ROW, MenuTarget::Guild) => open(id, Spot::Server).await,
                (USER_ROW, MenuTarget::User) => open(id, Spot::Person).await,
                _ => {}
            }
        }
    }
}
