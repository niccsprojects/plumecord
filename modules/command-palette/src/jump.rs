use plumecord_sdk::Unavailable;

use crate::Hook;
use crate::sunbird::plugin::discord::{RequestError, Response, get};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Button, ButtonStyle, Choice, Component, MenuTarget, MessageAction, Mounted, Node,
    add_menu_action, add_message_action, current_place, mount, open_url, toast,
};

const HEADER: &str = "header-start";
const LINKS: &str = "jump-links";
const ALSO_IN: &str = "channel-action";
const TOP: &str = "Jump To Top";
const FIRST: &str = "Jump To First Message";
const LAST: &str = "Jump To Last Message";
const MINE: &str = "Jump To My Last Message";

const POST_OF: &str = "SELECT 1 FROM channels c \
    JOIN channels f ON f.k = substr(c.k, 1, 20) || ':' || ?2 \
    WHERE c.k LIKE '%:' || ?1 \
    AND json_extract(CAST(c.v AS TEXT), '$.type') BETWEEN 10 AND 12 \
    AND CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER) = CAST(?2 AS INTEGER) \
    AND json_extract(CAST(f.v AS TEXT), '$.type') IN (15, 16) LIMIT 1";

const SERVER_OF: &str =
    "SELECT CAST(substr(k, 1, 20) AS INTEGER) FROM channels WHERE k LIKE '%:' || ?1 LIMIT 1";

const NO_HEADER: &str = "The bar over the chat was not found in this Discord version";
const NO_LINKS: &str = "This Discord version has no way to jump to a message";
const NO_MENUS: &str = "Not all menus on channels and DMs were found in this Discord version";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum End {
    First,
    Last,
}

#[expect(dead_code, reason = "each part stays while its toggle holds it")]
pub struct Arrow {
    links: Switch,
    node: Node,
    mounted: Mounted,
}

#[expect(dead_code, reason = "each part stays while its toggle holds it")]
pub struct Rows {
    links: Switch,
    menus: Vec<Switch>,
    actions: Vec<Action>,
}

fn links() -> Result<Switch, Unavailable> {
    take(LINKS).map_err(|_| NO_LINKS.into())
}

pub fn arrow() -> Result<Arrow, Unavailable> {
    let links = links()?;
    let missing = |_| Unavailable::from(NO_HEADER);
    let node = Node::create(
        Hook::JumpToTop.into(),
        &Component::Button(Button {
            label: TOP.to_owned(),
            icon: Some(Icon::Mana("ArrowLargeUp".to_owned())),
            style: ButtonStyle::Icon,
            active: false,
            disabled: false,
        }),
    )
    .map_err(missing)?;
    let mounted = mount(HEADER, &node).map_err(missing)?;
    Ok(Arrow {
        links,
        node,
        mounted,
    })
}

fn row(label: &str, conditional: bool) -> MessageAction {
    MessageAction {
        row: Choice {
            label: label.to_owned(),
            icon: None,
            danger: false,
        },
        priority: 0,
        conditional,
        children: Vec::new(),
    }
}

pub fn rows() -> Result<Rows, Unavailable> {
    let links = links()?;
    let missing = |_| Unavailable::from(NO_MENUS);
    let mut menus = Vec::new();
    let mut actions = Vec::new();
    for (hook, label) in [(Hook::FirstMessage, FIRST), (Hook::LastMessage, LAST)] {
        let tag = u32::from(hook);
        menus.push(take(&format!("{ALSO_IN}-{tag}")).map_err(missing)?);
        actions
            .push(add_menu_action(tag, MenuTarget::Channel, &row(label, false)).map_err(missing)?);
    }
    for (hook, label) in [(Hook::FirstByPerson, FIRST), (Hook::LastByPerson, LAST)] {
        actions.push(add_message_action(hook.into(), &row(label, true)).map_err(missing)?);
    }
    Ok(Rows {
        links,
        menus,
        actions,
    })
}

pub fn mine() -> Result<Rows, Unavailable> {
    let links = links()?;
    let missing = |_| Unavailable::from(NO_MENUS);
    let tag = u32::from(Hook::MyLast);
    let menu = take(&format!("{ALSO_IN}-{tag}")).map_err(missing)?;
    let action = add_menu_action(tag, MenuTarget::Channel, &row(MINE, false)).map_err(missing)?;
    Ok(Rows {
        links,
        menus: vec![menu],
        actions: vec![action],
    })
}

pub async fn go_to_mine(clicked: u64) {
    let channel = open_post(clicked).await.unwrap_or(clicked);
    let Some(me) = current_user() else {
        return;
    };
    let answer = get(format!("/channels/{channel}/messages?limit=100")).await;
    let Some(newest) = answered(&answer) else {
        return failed("messages", &answer);
    };
    let newest = newest.items();
    let by_me = |message: &&Json| {
        message
            .get("author")
            .and_then(|author| author.get("id")?.unsigned())
            == Some(me)
    };
    if let Some(message) = newest.iter().find(by_me).and_then(id_of) {
        return open(channel, message);
    }
    if newest.len() < 100 {
        return toast("You haven't written anything here");
    }
    let place = server_with(channel).await.map_or_else(
        || format!("/channels/{channel}/messages/search?"),
        |server| format!("/guilds/{server}/messages/search?channel_id={channel}&"),
    );
    let answer = get(format!(
        "{place}author_id={me}&sort_by=timestamp&sort_order=desc&include_nsfw=true"
    ))
    .await;
    open_hit(channel, &answer, "You haven't written anything here");
}

async fn server_with(channel: u64) -> Option<u64> {
    let found = sql(SERVER_OF.to_owned(), vec![format!("{channel:020}")])
        .await
        .ok()?;
    match found.rows.first()?.first()? {
        Cell::Integer(server) => u64::try_from(*server).ok().filter(|server| *server != 0),
        _ => None,
    }
}

pub fn is_in_server(message: &Message) -> bool {
    server_of(message).is_some()
}

fn server_of(message: &Message) -> Option<u64> {
    message.guild().or_else(|| current_place().guild)
}

fn id_of(message: &Json) -> Option<u64> {
    message.get("id")?.unsigned()
}

const fn newest_or_oldest(end: End) -> &'static str {
    match end {
        End::First => "after=0&limit=1",
        End::Last => "limit=1",
    }
}

pub async fn go_from_menu(channel: u64, end: End) {
    go(open_post(channel).await.unwrap_or(channel), end).await;
}

async fn open_post(forum: u64) -> Option<u64> {
    let open = current_place().channel.filter(|open| *open != forum)?;
    let args = [open, forum].map(|id| format!("{id:020}"));
    let found = sql(POST_OF.to_owned(), args.to_vec()).await.ok()?;
    (!found.rows.is_empty()).then_some(open)
}

pub async fn go(channel: u64, end: End) {
    let path = format!("/channels/{channel}/messages?{}", newest_or_oldest(end));
    let answer = get(path).await;
    match answered(&answer) {
        Some(messages) => match messages.items().first().and_then(id_of) {
            Some(message) => open(channel, message),
            None => toast("There are no messages here"),
        },
        None => failed("messages", &answer),
    }
}

pub async fn go_by_author(message: &Message, end: End) {
    let author = message.author().and_then(|author| author.id());
    let (Some(server), Some(channel), Some(author)) =
        (server_of(message), message.channel(), author)
    else {
        return;
    };
    let order = match end {
        End::First => "asc",
        End::Last => "desc",
    };
    let answer = get(format!(
        "/guilds/{server}/messages/search?author_id={author}&channel_id={channel}\
         &sort_by=timestamp&sort_order={order}&include_nsfw=true"
    ))
    .await;
    open_hit(
        channel,
        &answer,
        "No messages found from this person in this channel",
    );
}

fn open_hit(channel: u64, answer: &Result<Response, RequestError>, nothing: &str) {
    if let Ok(Response { status: 202, .. }) = answer {
        toast("Discord is still getting its search ready, try again in a moment");
        return;
    }
    match answered(answer) {
        Some(found) => match found.get("messages").as_ref().and_then(hit) {
            Some(message) => open(channel, message),
            None => toast(nothing),
        },
        None => failed("search", answer),
    }
}

fn hit(found: &Json) -> Option<u64> {
    let messages = found.items().first()?.items();
    messages
        .iter()
        .find(|message| message.get("hit").and_then(|hit| hit.boolean()) == Some(true))
        .or_else(|| messages.first())
        .and_then(id_of)
}

fn answered(answer: &Result<Response, RequestError>) -> Option<Json> {
    match answer {
        Ok(Response { status: 200, body }) => Json::parse(body),
        _ => None,
    }
}

fn failed(what: &str, answer: &Result<Response, RequestError>) {
    let why = match answer {
        Ok(response) => response.status.to_string(),
        Err(err) => err.name().to_owned(),
    };
    write(
        Level::Warn,
        &format!("jump: no {what} from Discord ({why})"),
    );
    toast(match answer {
        Ok(Response { status: 400, .. }) => "This channel has no messages to jump to",
        Ok(Response { status: 403, .. }) => "You can't read the messages there",
        Ok(Response { status: 429, .. }) => "That was too fast for Discord, wait a moment",
        _ => "Discord didn't answer, try again",
    });
}

fn open(channel: u64, message: u64) {
    if let Err(err) = open_url(&format!("plumecord:message/{channel}/{message}")) {
        write(
            Level::Warn,
            &format!("jump: Discord did not jump ({})", err.name()),
        );
        toast("Couldn't jump there");
    }
}
