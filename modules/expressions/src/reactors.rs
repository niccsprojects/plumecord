use std::cell::{Cell as Flag, RefCell};

use plumecord_sdk::{
    Overwrite, Pacer, Relationships, Unavailable, channel_permissions, retry_after_ms,
};
use sunbird_sdk::Event;

use crate::faces::{Emoji, Job, Known, Limits, MOST_REACTIONS, Reaction, emoji_in};
use crate::host::{say_once, sleep_until};
use crate::json::{flag, text, unsigned};
use crate::sunbird::plugin::discord::{
    Endpoint, Interceptor, Method, Request, Route, get, observe,
};
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, defer, now, sleep};
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Spec, Value, get as setting};
use crate::sunbird::plugin::stores::{Cell, find_message, sql};
use crate::sunbird::plugin::ui::{Decorator, Glyph, GlyphArt, Piece, Rendered, decorate};
use crate::{Hook, fields, is_watching, redraw, relationships};

const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="8" fill="currentColor"/></svg>"#;
pub const CLICKABLE: &str = "clickableAvatars";
const REACTION_LIMIT: &str = "reactionLimit";
const REACTOR_LIMIT: &str = "reactorLimit";
const NOT_READ_ONLY: &str = "disableReadOnlyChannels";
const SEND_MESSAGES: u64 = 1 << 11;
const SEND_IN_THREADS: u64 = 1 << 38;
const GAP_MS: u64 = 1_000;
const LOOK_MS: u32 = 400;
const MOST_REFUSED: u8 = 3;
const REFUSED_MS: u64 = 600_000;
const AVATARS: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.avatar') FROM users \
    WHERE k IN (SELECT printf('%020d', value) FROM json_each(?))";
const ROOM: &str = "SELECT json_extract(CAST(c.v AS TEXT), '$.type'), \
    json_extract(CAST(coalesce(p.v, c.v) AS TEXT), '$.permission_overwrites'), \
    substr(c.k, 1, 20), json_extract(CAST(g.v AS TEXT), '$.properties.owner_id'), \
    json_extract(CAST(g.v AS TEXT), '$.roles'), json_extract(CAST(m.v AS TEXT), '$.roles') \
    FROM channels c JOIN guilds g ON g.k = substr(c.k, 1, 20) \
    JOIN members m ON m.k = g.k || ':' || ?2 \
    LEFT JOIN channels p ON json_extract(CAST(c.v AS TEXT), '$.type') BETWEEN 10 AND 12 \
    AND p.k = g.k || ':' || printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER)) \
    WHERE c.k LIKE '%:' || ?1 LIMIT 1";
const EVENTS: [(Hook, &str); 6] = [
    (Hook::Add, "MESSAGE_REACTION_ADD"),
    (Hook::AddMany, "MESSAGE_REACTION_ADD_MANY"),
    (Hook::Remove, "MESSAGE_REACTION_REMOVE"),
    (Hook::Clear, "MESSAGE_REACTION_REMOVE_ALL"),
    (Hook::ClearEmoji, "MESSAGE_REACTION_REMOVE_EMOJI"),
    (Hook::Ready, "READY"),
];

pub struct Watch {
    decorator: Decorator,
    _read: Interceptor,
    _events: Vec<Subscription>,
    _people: Vec<Subscription>,
}

impl Watch {
    pub fn redraw(&self, id: Option<u64>) {
        self.decorator.invalidate(id);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        PEOPLE.set(Relationships::new());
        forget();
    }
}

thread_local! {
    static KNOWN: RefCell<Known> = RefCell::new(Known::default());
    static PEOPLE: RefCell<Relationships> = const { RefCell::new(Relationships::new()) };
    static PACER: RefCell<Pacer> = RefCell::new(Pacer::new(GAP_MS));
    static BUSY: Flag<bool> = const { Flag::new(false) };
    static REFUSED: Flag<u8> = const { Flag::new(0) };
}

pub fn watch() -> Result<Watch, Unavailable> {
    let missing = "reactions were not found in this Discord version, so no avatars show";
    let decorator =
        decorate(Hook::Faces.into(), "reaction-pill", 0).map_err(|_| Unavailable::from(missing))?;
    let all = Filter::default();
    let events = EVENTS
        .into_iter()
        .chain([(Hook::Delete, Event::MessageDelete.name())])
        .map(|(hook, event)| (hook, subscribe(hook.into(), event, all)))
        .filter(|(hook, held)| held.is_ok() || !matches!(hook, Hook::AddMany | Hook::Ready))
        .map(|(_, held)| held)
        .collect::<Result<_, _>>()
        .map_err(|_| Unavailable::from(missing))?;
    Ok(Watch {
        decorator,
        _read: observe(
            Hook::Read.into(),
            &Route {
                method: Some(Method::Get),
                endpoint: Endpoint::Named("reactors".to_owned()),
            },
        ),
        _events: events,
        _people: relationships::follow(Hook::Person.into()).unwrap_or_default(),
    })
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::switch(
            CLICKABLE,
            "Avatars open profiles",
            "When off, a click on an avatar adds your reaction",
            true,
        ),
        fields::number(
            REACTION_LIMIT,
            "Reaction limit",
            "No avatars on messages with more different reactions than this",
            MOST_REACTIONS,
        ),
        fields::number(
            REACTOR_LIMIT,
            "People limit",
            "No avatars on reactions with more people, 0 for no limit",
            0.0,
        ),
        fields::switch(
            NOT_READ_ONLY,
            "Not in read-only channels",
            "No avatars where you can't write, like announcements",
            false,
        ),
    ]
}

fn limits() -> Limits {
    let number = |key: &str, default: f64| match setting(key) {
        Value::Number(number) => number,
        _ => default,
    };
    Limits {
        reactions: number(REACTION_LIMIT, MOST_REACTIONS),
        people: number(REACTOR_LIMIT, 0.0),
        only_where_i_write: fields::is_on(NOT_READ_ONLY),
    }
}

pub fn limit() -> bool {
    KNOWN.with_borrow_mut(|known| known.limit(limits()))
}

pub fn forget() {
    KNOWN.take();
    limit();
    leave_out();
}

fn leave_out() -> bool {
    let front = current_user();
    let people = PEOPLE.with_borrow(|people| {
        people
            .iter()
            .filter(|_| people.knows(front))
            .filter(|person| person.blocked() || person.ignored)
            .map(|person| person.user)
            .collect()
    });
    KNOWN.with_borrow_mut(|known| known.leave_out(people))
}

pub async fn know_people() {
    let known = PEOPLE.with_borrow(|people| people.knows(current_user()));
    if is_watching() && !known && relationships::load(&PEOPLE).await.is_ok() && leave_out() {
        redraw(None);
    }
}

pub async fn person(payload: &Payload) {
    relationships::take(&PEOPLE, payload);
    if leave_out() {
        redraw(None);
    }
    if relationships::settle(&PEOPLE).await.is_ok() && leave_out() {
        redraw(None);
    }
}

fn emoji_of(json: &Json, burst: bool) -> Option<Emoji> {
    let emoji = json.get("emoji")?;
    let id = unsigned(&emoji, "id");
    let name = text(&emoji, "name").unwrap_or_default();
    (id.is_some() || !name.is_empty()).then_some(Emoji { id, name, burst })
}

fn meet(known: &mut Known, user: &Json) -> Option<u64> {
    let id = unsigned(user, "id")?;
    known.meet(id, text(user, "avatar").as_deref());
    Some(id)
}

fn joined(json: &Json) -> Option<(u64, Vec<(Emoji, u64)>)> {
    let message = unsigned(json, "message_id")?;
    let burst = flag(json, "burst");
    if let Some(reactions) = json.get("reactions") {
        let people = reactions
            .items()
            .iter()
            .filter_map(|reaction| Some((emoji_of(reaction, burst)?, reaction.get("users")?)))
            .flat_map(|(emoji, users)| {
                users
                    .items()
                    .iter()
                    .filter_map(Json::unsigned)
                    .map(|user| (emoji.clone(), user))
                    .collect::<Vec<_>>()
            })
            .collect();
        return Some((message, people));
    }
    if let Some(user) = json.get("member").and_then(|member| member.get("user")) {
        KNOWN.with_borrow_mut(|known| meet(known, &user));
    }
    let person = (emoji_of(json, burst)?, unsigned(json, "user_id")?);
    Some((message, vec![person]))
}

pub async fn event(hook: Hook, json: &Json) {
    if hook == Hook::Ready {
        forget();
        redraw(None);
        return;
    }
    if matches!(hook, Hook::Add | Hook::AddMany) {
        let Some((message, people)) = joined(json) else {
            return;
        };
        let (changed, strangers) = KNOWN.with_borrow_mut(|known| {
            if !known.is_looked_at(message) {
                return (false, Vec::new());
            }
            let mut changed = false;
            for (emoji, person) in &people {
                changed |= known.joined(message, emoji, *person);
            }
            let strangers = people
                .iter()
                .map(|(_, person)| *person)
                .filter(|person| !known.is_met(*person))
                .collect::<Vec<_>>();
            (changed, strangers)
        });
        if !strangers.is_empty() {
            recall(&strangers).await;
        }
        if changed {
            redraw(Some(message));
        }
        return;
    }
    let changed = KNOWN.with_borrow_mut(|known| {
        if hook == Hook::Delete {
            known.delete(unsigned(json, "id")?);
            return None;
        }
        let message = unsigned(json, "message_id")?;
        let burst = flag(json, "burst");
        let changed = match hook {
            Hook::Clear => known.clear(message),
            Hook::ClearEmoji => known.clear_emoji(message, &emoji_of(json, burst)?),
            _ => known.left(message, &emoji_of(json, burst)?, unsigned(json, "user_id")?),
        };
        changed.then_some(message)
    });
    if changed.is_some() {
        redraw(changed);
    }
}

async fn recall(people: &[u64]) {
    let Ok(rows) = sql(AVATARS.to_owned(), vec![format!("{people:?}")]).await else {
        return;
    };
    KNOWN.with_borrow_mut(|known| {
        for row in &rows.rows {
            let id = match row.first() {
                Some(Cell::Text(id)) => id.parse().ok(),
                Some(Cell::Integer(id)) => u64::try_from(*id).ok(),
                _ => None,
            };
            let avatar = match row.get(1) {
                Some(Cell::Text(avatar)) => Some(avatar.as_str()),
                _ => None,
            };
            if let Some(id) = id {
                known.meet(id, avatar);
            }
        }
    });
}

pub fn read(request: &Request, body: &Body) -> Option<u64> {
    let message = request.message?;
    let burst = request
        .query
        .iter()
        .any(|(key, value)| key == "type" && value == "1");
    let emoji = emoji_in(&request.path, burst)?;
    keep(message, &emoji, &body.json()?).then_some(message)
}

fn keep(message: u64, emoji: &Emoji, users: &Json) -> bool {
    KNOWN.with_borrow_mut(|known| {
        if !known.is_looked_at(message) {
            return false;
        }
        let people = users
            .items()
            .iter()
            .filter_map(|user| meet(known, user))
            .collect::<Vec<_>>();
        known.answered(message, emoji, &people)
    })
}

fn reactions_of(message: &Json) -> Vec<Reaction> {
    let number = |json: &Json, key: &str| {
        unsigned(json, key).map_or(0, |count| usize::try_from(count).unwrap_or(usize::MAX))
    };
    message
        .get("reactions")
        .map_or_default(|list| list.items())
        .iter()
        .flat_map(|reaction| {
            let details = reaction.get("count_details");
            let super_ones = details.as_ref().map_or_else(
                || number(reaction, "burst_count"),
                |json| number(json, "burst"),
            );
            let plain = details.as_ref().map_or_else(
                || number(reaction, "count").saturating_sub(super_ones),
                |json| number(json, "normal"),
            );
            [(false, plain), (true, super_ones)]
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .filter_map(|(burst, count)| Some(Reaction::new(emoji_of(reaction, burst)?, count)))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn parsed(row: &[Cell], at: usize) -> Option<Json> {
    match row.get(at)? {
        Cell::Text(text) => Json::parse(text),
        _ => None,
    }
}

async fn is_read_only(channel: u64) -> Option<bool> {
    let me = current_user()?;
    let args = [channel, me].map(|id| format!("{id:020}"));
    let rows = sql(ROOM.to_owned(), args.to_vec()).await.ok()?;
    let row = rows.rows.first()?;
    let id = |at: usize| match row.get(at) {
        Some(Cell::Text(id)) => id.parse::<u64>().ok(),
        _ => None,
    };
    if id(3) == Some(me) {
        return Some(false);
    }
    let guild = id(2)?;
    let roles = parsed(row, 4)?;
    let mine = parsed(row, 5)?
        .items()
        .iter()
        .filter_map(Json::unsigned)
        .collect::<Vec<_>>();
    let roles = match roles.kind() {
        Kind::Object => roles.entries().into_iter().map(|(_, role)| role).collect(),
        _ => roles.items(),
    };
    let base = roles
        .iter()
        .filter(|role| unsigned(role, "id").is_some_and(|id| id == guild || mine.contains(&id)))
        .filter_map(|role| unsigned(role, "permissions"))
        .fold(0, |all, permissions| all | permissions);
    let overwrites = parsed(row, 1)
        .map_or_default(|rules| rules.items())
        .iter()
        .filter_map(|rule| {
            let bits = |key| unsigned(rule, key).unwrap_or_default();
            Some(Overwrite {
                id: unsigned(rule, "id")?,
                member: unsigned(rule, "type")? == 1,
                allow: bits("allow"),
                deny: bits("deny"),
            })
        })
        .collect::<Vec<_>>();
    let needed = match row.first() {
        Some(Cell::Integer(10..=12)) => SEND_IN_THREADS,
        _ => SEND_MESSAGES,
    };
    Some(channel_permissions(base, guild, me, &mine, &overwrites) & needed == 0)
}

async fn learn_room(id: u64) {
    let Some(channel) = KNOWN.with_borrow(|known| known.unsure_room(id)) else {
        return;
    };
    KNOWN.with_borrow_mut(|known| known.ask_room(channel));
    let user = current_user();
    let read_only = is_read_only(channel).await.unwrap_or(false);
    if current_user() == user {
        KNOWN.with_borrow_mut(|known| known.learn_room(channel, read_only));
        redraw(None);
    }
}

pub async fn look(id: u64) {
    if KNOWN.with_borrow(|known| known.is_looked_at(id)) {
        learn_room(id).await;
        load().await;
        return;
    }
    let user = current_user();
    let Some(message) = find_message(id).await else {
        say_once(
            Level::Warn,
            "who reacted: a message on screen was not found, its reactions stay plain, told once",
        );
        return;
    };
    let Some(channel) = message.channel() else {
        return;
    };
    if !is_watching() || current_user() != user {
        return;
    }
    let reactions = reactions_of(&message.json());
    KNOWN.with_borrow_mut(|known| known.look(id, channel, reactions));
    learn_room(id).await;
    load().await;
}

async fn load() {
    if BUSY.replace(true) {
        return;
    }
    while is_watching() && KNOWN.with_borrow(Known::has_work) {
        let Some(start) = PACER.with_borrow_mut(|pacer| pacer.next(now())) else {
            break;
        };
        sleep_until(start.saturating_sub(u64::from(LOOK_MS))).await;
        KNOWN.with_borrow_mut(Known::look_away);
        redraw(None);
        sleep(LOOK_MS).await;
        sleep_until(start).await;
        let job = KNOWN.with_borrow(Known::next).filter(|_| is_watching());
        let Some(job) = job else {
            PACER.with_borrow_mut(|pacer| pacer.done(now()));
            break;
        };
        if ask(&job).await {
            redraw(Some(job.message));
        }
    }
    BUSY.set(false);
}

async fn ask(job: &Job) -> bool {
    say_once(
        Level::Info,
        "who reacted: asked Discord who gave a reaction on screen, told once",
    );
    let user = current_user();
    let answer = get(job.path.clone()).await;
    let at = now();
    PACER.with_borrow_mut(|pacer| pacer.done(at));
    if current_user() != user || !is_watching() {
        return false;
    }
    let body = answer
        .as_ref()
        .ok()
        .and_then(|response| Json::parse(&response.body));
    let status = answer.map_or(0, |response| response.status);
    if status == 429 {
        let refused = REFUSED.get() + 1;
        let asked = retry_after_ms(body.and_then(|body| body.get("retry_after")?.number()));
        let pause = if refused < MOST_REFUSED {
            REFUSED.set(refused);
            asked
        } else {
            REFUSED.set(0);
            asked.max(REFUSED_MS)
        };
        PACER.with_borrow_mut(|pacer| pacer.pause_until(at.saturating_add(pause)));
        write(
            Level::Warn,
            &format!("who reacted: Discord asked to wait, the next request is in {pause} ms"),
        );
        return false;
    }
    REFUSED.set(0);
    if status == 200
        && let Some(users) = body
    {
        return keep(job.message, &job.emoji, &users);
    }
    KNOWN.with_borrow_mut(|known| known.answered(job.message, &job.emoji, &[]))
}

pub fn render(id: u64) -> Option<Rendered> {
    let opens = !matches!(setting(CLICKABLE), Value::Switch(false));
    let (pieces, look) = KNOWN.with_borrow_mut(|known| {
        known.mark_drawn(id);
        let pieces = known
            .faces(id)
            .into_iter()
            .map(|(reaction, faces)| Piece {
                text: if opens {
                    faces
                        .iter()
                        .fold(reaction, |text, (person, _)| format!("{text}\n{person}"))
                } else {
                    reaction
                },
                color: None,
                icons: faces
                    .into_iter()
                    .map(|(_, uri)| Glyph {
                        art: GlyphArt::Svg(DOT.to_owned()),
                        color: None,
                        uri: Some(uri.to_owned()),
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        let look = !known.is_looked_at(id)
            || known.unsure_room(id).is_some()
            || !BUSY.get() && known.has_work();
        (pieces, look)
    });
    if look {
        defer(Hook::Look.into(), id);
    }
    (!pieces.is_empty()).then_some(Rendered { pieces, tint: None })
}
