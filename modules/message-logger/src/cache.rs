use std::cell::RefCell;
use std::collections::HashMap;

use plumecord_sdk::AccountScope;

use crate::entries::{Entry, STATE, entry_from_json};
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell, sql};

const KNOWN_LIMIT: usize = 2048;

thread_local! {
    static KNOWN: RefCell<AccountScope<HashMap<u64, bool>>> = const { RefCell::new(AccountScope::new()) };
}

async fn channel_key(channel: u64) -> Option<Option<String>> {
    let rows = sql(
        "SELECT k FROM channels WHERE k LIKE ? LIMIT 1".to_owned(),
        vec![format!("%:{channel:020}")],
    )
    .await
    .inspect_err(|err| write(Level::Warn, &format!("reading channel {channel}: {err:?}")))
    .ok()?;
    Some(rows.rows.first().and_then(|row| cell_text(row.first())))
}

pub async fn channel_guild(channel: u64) -> Option<Option<u64>> {
    let key = channel_key(channel).await??;
    let (guild, _) = key.split_once(':')?;
    let guild = guild.parse().ok()?;
    Some((guild != 0).then_some(guild))
}

pub async fn cached(id: u64, channel: Option<u64>) -> Result<Option<Entry>, String> {
    let (query, key) = channel.map_or_else(
        || {
            (
                "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1",
                format!("%{id:020}"),
            )
        },
        |channel| {
            (
                "SELECT CAST(v AS TEXT) FROM messages WHERE k = ? LIMIT 1",
                format!("{channel:020}:{id:020}"),
            )
        },
    );
    let rows = sql(query.to_owned(), vec![key])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("reading message {id}: {err:?}")))?;
    Ok(rows
        .rows
        .first()
        .and_then(|row| cell_text(row.first()))
        .and_then(|text| entry_from_json(id, &text)))
}

pub async fn channel_known(front: Option<u64>, channel: u64) -> Option<bool> {
    let cached = KNOWN.with_borrow_mut(|known| {
        known.with_front(front, |_, channels| channels.get(&channel).copied())
    })?;
    if cached.is_some() {
        return cached;
    }
    let known = channel_key(channel).await?.is_some();
    if current_user() != front {
        return None;
    }
    KNOWN.with_borrow_mut(|scope| {
        scope.with_front(front, |_, channels| {
            if channels.len() >= KNOWN_LIMIT {
                channels.clear();
            }
            channels.insert(channel, known);
        })
    })?;
    Some(known)
}

async fn channel_read(channel: u64) -> Option<bool> {
    sql(
        "SELECT 1 FROM messages WHERE k >= ? AND k < ? LIMIT 1".to_owned(),
        vec![format!("{channel:020}:"), format!("{channel:020};")],
    )
    .await
    .inspect_err(|err| write(Level::Warn, &format!("reading channel {channel}: {err:?}")))
    .ok()
    .map(|found| !found.rows.is_empty())
}

pub async fn held(id: u64, channel: u64) -> Option<bool> {
    let held = cached(id, Some(channel)).await.ok()?.is_some();
    if !held && STATE.with_borrow(|state| state.dropped.contains(&id)) {
        return channel_read(channel).await;
    }
    Some(held)
}

pub fn cell_text(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Text(text) => Some(text.clone()),
        Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
        _ => None,
    }
    .filter(|text| !text.is_empty())
}

pub async fn rows(query: String, args: Vec<String>) -> Vec<Vec<Cell>> {
    match sql(query, args).await {
        Ok(rows) => rows.rows,
        Err(err) => {
            write(Level::Warn, &format!("reading the cache: {err:?}"));
            Vec::new()
        }
    }
}
