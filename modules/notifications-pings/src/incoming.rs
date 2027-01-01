use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::json::unsigned;
use crate::rules::{Kind, Mention, Message, Rules, Spot, Verdict, decide};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription};
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::rewrite::intercept;
use crate::{Hook, Toggle, dms, keywords, on, people, titles};

const EVENTS: [&str; 2] = ["MESSAGE_CREATE@front", "MESSAGE_UPDATE@front"];
const CREATED: &str = "MESSAGE_CREATE";
const ALERT: &str = "plumecord_alert";
const GROUP: u64 = 3;

pub struct Hooks {
    _events: Vec<Subscription>,
}

thread_local! {
    static HOOKS: RefCell<Weak<Hooks>> = const { RefCell::new(Weak::new()) };
    static RULES: RefCell<Rules> = RefCell::default();
}

pub fn hooks() -> Result<Rc<Hooks>, String> {
    if let Some(hooks) = HOOKS.with_borrow(Weak::upgrade) {
        return Ok(hooks);
    }
    let events = EVENTS
        .iter()
        .map(|event| intercept(Hook::Incoming.into(), event, Filter::default()))
        .collect::<Result<_, _>>()
        .map_err(|_| "this Discord version does not pass on new messages".to_owned())?;
    let hooks = Rc::new(Hooks { _events: events });
    HOOKS.set(Rc::downgrade(&hooks));
    Ok(hooks)
}

pub fn learn_rules() {
    RULES.set(Rules {
        silenced: on(Toggle::SilenceUsers).then(people::silenced),
        replies: on(Toggle::ReplyPingControl).then(people::replies),
        one_ping: on(Toggle::OnePingPerDM).then(dms::rule),
    });
}

fn is(user: &Json, id: u64) -> bool {
    unsigned(user, "id") == Some(id)
}

fn joined(users: impl Iterator<Item = String>) -> String {
    format!("[{}]", users.collect::<Vec<_>>().join(","))
}

fn kind(message: &Json) -> Kind {
    if unsigned(message, "guild_id").is_some() {
        Kind::Server
    } else if unsigned(message, "channel_type") == Some(GROUP) {
        Kind::Group
    } else {
        Kind::Person
    }
}

fn apply(
    message: &Json,
    me: Option<&Json>,
    id: u64,
    verdict: Verdict,
    mentioned: &[Json],
    title: Option<&str>,
    card: bool,
) {
    let users = mentioned.iter().map(Json::to_text);
    match verdict.mention {
        Mention::Keep => {}
        Mention::Add => {
            let users = users.chain(me.map(Json::to_text));
            message.set("mentions", &joined(users));
        }
        Mention::Remove => {
            let others = mentioned.iter().filter(|user| !is(user, id));
            message.set("mentions", &joined(others.map(Json::to_text)));
        }
    }
    if verdict.silenced {
        message.set("mention_everyone", "false");
        message.set("mention_roles", "[]");
    }
    if verdict.quiet {
        dms::held_back();
    }
    if verdict.quiet || title.is_some() || card {
        let title = title.unwrap_or("null");
        message.set(
            ALERT,
            &format!(
                r#"{{"quiet":{},"title":{title},"card":{card}}}"#,
                verdict.quiet
            ),
        );
    }
}

fn mentioned(message: &Json) -> Vec<Json> {
    message
        .get("mentions")
        .filter(|users| users.kind() == JsonKind::Array)
        .map_or_default(|users| users.items())
}

fn spot(author: &Json, id: u64, channel: u64, server: Option<u64>) -> Spot {
    Spot {
        author: id,
        bot: author.get("bot").and_then(|bot| bot.boolean()) == Some(true),
        channel,
        server,
    }
}

fn is_silenced(author: u64) -> bool {
    RULES.with_borrow(|rules| {
        rules
            .silenced
            .as_ref()
            .is_some_and(|silenced| silenced.contains(&author))
    })
}

pub fn loaded(message: &Json, id: u64, channel: u64, server: Option<u64>, left: &mut u64) {
    let Some(author) = message.get("author") else {
        return;
    };
    let Some(from) = unsigned(&author, "id").filter(|&from| from != id) else {
        return;
    };
    let spot = spot(&author, from, channel, server);
    let Some(word) = keywords::hit(message, &spot, left) else {
        return;
    };
    let mentioned = mentioned(message);
    if !is_silenced(from)
        && !mentioned.iter().any(|user| is(user, id))
        && let Some(me) = keywords::me(id)
    {
        let users = mentioned.iter().map(Json::to_text);
        message.set("mentions", &joined(users.chain([me.to_text()])));
    }
    keywords::found(id, message, &spot, &word, true);
}

pub fn rewrite(payload: &Payload) {
    let message = payload.json();
    let (Some(id), Some(author)) = (current_user(), message.get("author")) else {
        return;
    };
    let (Some(from), Some(channel), Some(number)) = (
        unsigned(&author, "id"),
        unsigned(&message, "channel_id"),
        unsigned(&message, "id"),
    ) else {
        return;
    };
    let kind = kind(&message);
    let own = from == id;
    let created = payload.event() == CREATED;
    let chat = created && kind != Kind::Server && on(Toggle::OnePingPerDM);
    if own {
        if on(Toggle::KeywordNotify) {
            keywords::remember_me(id, &author);
        }
        if chat {
            dms::read(channel, number);
        }
        return;
    }
    let mentioned = mentioned(&message);
    let spot = spot(&author, from, channel, unsigned(&message, "guild_id"));
    let mut left = keywords::BUDGET_MS;
    let word = on(Toggle::KeywordNotify)
        .then(|| keywords::hit(&message, &spot, &mut left))
        .flatten();
    let answered = message
        .get("referenced_message")
        .and_then(|answered| answered.get("author"))
        .filter(|author| is(author, id));
    if let Some(me) = answered.as_ref().filter(|_| on(Toggle::KeywordNotify)) {
        keywords::remember_me(id, me);
    }
    let seen = Message {
        author: from,
        own,
        kind,
        mentions_me: mentioned.iter().any(|user| is(user, id)),
        everyone: message
            .get("mention_everyone")
            .and_then(|flag| flag.boolean())
            == Some(true),
        answers_me: answered.is_some(),
        keyword: word.is_some(),
        first_unread: !chat || dms::arrived(channel, number),
    };
    let verdict = RULES.with_borrow(|rules| decide(rules, &seen));
    let me = answered.or_else(|| word.as_ref().and_then(|_| keywords::me(id)));
    if let Some(word) = word {
        let told = verdict.silenced || me.is_some() || seen.mentions_me;
        keywords::found(id, &message, &spot, &word, told);
    }
    let title = (created && on(Toggle::NotificationTitle))
        .then(|| titles::title(&message, kind, &author, &mentioned))
        .flatten();
    apply(
        &message,
        me.as_ref(),
        id,
        verdict,
        &mentioned,
        title.as_deref(),
        created && on(Toggle::ToastNotifications),
    );
}
