use std::cell::RefCell;
use std::collections::HashSet;

use plumecord_sdk::AccountScope;

use crate::cache::{cell_text, rows};
use crate::entries::{Entry, STATE};
use crate::json::{flag, items};
use crate::options::{
    ALWAYS_CURRENT, ALWAYS_DMS, IGNORE_CHANNELS, IGNORE_MUTED, Options, ignore_list, switch,
};
use crate::rules::{parse_ids, shown_to};
use crate::sunbird::plugin::entities::{Message, MessageFlags, User};
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::ui::current_place;
use crate::{Toggle, host, redraw};

const MUTED_SERVERS: &str = "SELECT k FROM user_guild_settings WHERE json_extract(CAST(v AS TEXT), '$.muted') = 1 AND coalesce(json_extract(CAST(v AS TEXT), '$.mute_config.end_time'), '9') > strftime('%Y-%m-%dT%H:%M:%S', 'now')";
const MUTED_CHANNELS: &str = "SELECT json_extract(o.value, '$.channel_id') FROM user_guild_settings g, json_each(CAST(g.v AS TEXT), '$.channel_overrides') o WHERE json_extract(o.value, '$.muted') = 1 AND coalesce(json_extract(o.value, '$.mute_config.end_time'), '9') > strftime('%Y-%m-%dT%H:%M:%S', 'now')";
const UNDER: &str = "WITH RECURSIVE room(id, parent) AS MATERIALIZED (SELECT json_extract(CAST(v AS TEXT), '$.id'), json_extract(CAST(v AS TEXT), '$.parent_id') FROM channels), under(id) AS (SELECT value FROM json_each(?) UNION SELECT room.id FROM room JOIN under ON room.parent = under.id) SELECT id FROM under";

thread_local! {
    static MUTED: RefCell<AccountScope<HashSet<u64>>> = const { RefCell::new(AccountScope::new()) };
    static LEFT_OUT: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
}

pub fn excluded_id(list: &str, id: Option<u64>) -> bool {
    id.is_some_and(|id| parse_ids(list).contains(&id))
}

pub fn excluded(
    options: &Options,
    author: Option<u64>,
    channel: Option<u64>,
    guild: Option<u64>,
    bot: Option<bool>,
    kept: bool,
    pinged: bool,
) -> bool {
    let place = [author, channel];
    let never = |id| excluded_id(&options.never_log, id);
    let always = |id| excluded_id(&options.always_log, id);
    if excluded_id(&options.ignore_users, author)
        || excluded_id(&options.ignore_channels, channel)
        || channel.is_some_and(|id| LEFT_OUT.with_borrow(|ids| ids.contains(&id)))
        || place.into_iter().any(never)
    {
        return true;
    }
    if place.into_iter().any(always) {
        return false;
    }
    if excluded_id(&options.ignore_guilds, guild) || never(guild) {
        return true;
    }
    !always(guild)
        && ((options.ignore_bots && bot == Some(true))
            || (options.ignore_muted
                && !(options.keep_pings && pinged)
                && !always_open(channel, guild, kept)
                && muted(channel, guild)))
}

pub fn pings(message: &Json, account: Option<u64>) -> bool {
    account.is_some()
        && (flag(message, "mention_everyone")
            || items(message, "mentions")
                .iter()
                .any(|user| user.get("id").and_then(|id| id.unsigned()) == account))
}

fn always_open(channel: Option<u64>, guild: Option<u64>, kept: bool) -> bool {
    host::wanted(Toggle::MessageLoggerEnhanced)
        && ((guild.is_none() && switch(ALWAYS_DMS))
            || (switch(ALWAYS_CURRENT)
                && (kept || (channel.is_some() && current_place().channel == channel))))
}

fn muted(channel: Option<u64>, guild: Option<u64>) -> bool {
    MUTED
        .with_borrow_mut(|muted| {
            muted.with_front(current_user(), |_, ids| {
                [channel, guild]
                    .into_iter()
                    .flatten()
                    .any(|id| ids.contains(&id))
            })
        })
        .unwrap_or(false)
}

async fn under(ids: &HashSet<u64>) -> HashSet<u64> {
    if ids.is_empty() {
        return HashSet::new();
    }
    let ids = ids.iter().map(|id| format!("\"{id}\"")).collect::<Vec<_>>();
    rows(UNDER.to_owned(), vec![format!("[{}]", ids.join(","))])
        .await
        .iter()
        .filter_map(|row| cell_text(row.first())?.parse().ok())
        .collect()
}

pub async fn load_ignored() {
    if !host::wanted(Toggle::MessageLogger) {
        return;
    }
    let listed = ignore_list(IGNORE_CHANNELS);
    let found = under(&parse_ids(&listed).into_iter().collect()).await;
    if ignore_list(IGNORE_CHANNELS) == listed && LEFT_OUT.replace(found.clone()) != found {
        redraw(None);
    }
}

pub async fn load_muted() {
    if !switch(IGNORE_MUTED) || !host::wanted(Toggle::MessageLogger) {
        return;
    }
    let front = current_user();
    let mut found = HashSet::new();
    for query in [MUTED_SERVERS, MUTED_CHANNELS] {
        found.extend(
            rows(query.to_owned(), Vec::new())
                .await
                .iter()
                .filter_map(|row| cell_text(row.first())?.parse::<u64>().ok()),
        );
    }
    found.extend(under(&found).await);
    if current_user() != front {
        return;
    }
    let _ = MUTED.with_borrow_mut(|muted| muted.with_front(front, |_, ids| *ids = found));
    redraw(None);
}

pub fn excluded_entry(options: &Options, entry: &Entry, account: Option<u64>) -> bool {
    !shown_to(entry.owner, account)
        || (options.ignore_self && (account.is_none() || entry.author == account))
        || excluded(
            options,
            entry.author,
            entry.channel,
            entry.guild,
            entry.bot,
            true,
            entry.pinged,
        )
}

pub fn ignored(options: &Options, message: &Message) -> bool {
    let author = message.author();
    message.flags().contains(MessageFlags::EPHEMERAL)
        || (options.ignore_webhooks
            && message
                .json()
                .get("webhook_id")
                .is_some_and(|id| id.kind() != JsonKind::Null))
        || excluded(
            options,
            author.as_ref().and_then(User::id),
            message.channel(),
            message.guild(),
            Some(author.is_some_and(|author| author.bot())),
            false,
            options.keep_pings && pings(&message.json(), current_user()),
        )
}

pub const fn own(options: &Options, author: Option<u64>, account: Option<u64>) -> bool {
    options.ignore_self
        && match (author, account) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(author), Some(account)) => author == account,
        }
}

pub fn unwanted(options: &Options, message: &Message) -> bool {
    let author = message.author().and_then(|author| author.id());
    ignored(options, message)
        || (options.ignore_self
            && author.is_some()
            && author == STATE.with_borrow(|state| state.account))
}
