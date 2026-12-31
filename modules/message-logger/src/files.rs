use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::HashSet;

use crate::drawing::CHAT_TYPES;
use crate::entries::{
    AttachmentData, CHANGES_LIMIT, Change, Entry, LIMIT, STATE, has_history, last_at,
};
use crate::json::items;
use crate::options::Options;
use crate::rules::{
    AT_MOST, CAPS, Caps, Read, Size, clipped, copied, discord_file, export, instant, keep,
    plain_name, sane, told, written_at,
};
use crate::saving::{
    Kept, LOAD_SLICE, SavedRow, bound, changed, cutoff, kept_rows, merge, restored_row,
    rows_to_share,
};
use crate::sunbird::plugin::host::{current_user, now, sleep};
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::toast;
use crate::{FromJson, ToJson, redraw, window};

const FILE: &str = "plumecord:file";
const WAITING: &str = "\"waiting\"";
const NAME: &str = "message-log.json";
const POLL_MS: u32 = 200;
const REPLY: u64 = 19;
const PEOPLE: usize = 100;

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

struct Busy;

impl Busy {
    fn start() -> Option<Self> {
        (!BUSY.replace(true)).then_some(Self)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        storage::delete(FILE);
        BUSY.set(false);
    }
}

struct Found {
    id: u64,
    entry: Entry,
    size: Size,
}

async fn answer() -> Option<Json> {
    loop {
        let text = storage::get(FILE)?;
        if text != WAITING {
            return Json::parse(&text);
        }
        sleep(POLL_MS).await;
    }
}

async fn asked(key: &str, json: &str) -> Option<Json> {
    if storage::set(key, json).is_err() {
        toast("Another file window is still open");
        return None;
    }
    let answer = answer().await?;
    if let Some(refused) = answer.get("refused").and_then(|text| text.text()) {
        toast(&refused);
        return None;
    }
    (answer.kind() == Kind::Object).then_some(answer)
}

pub fn account() -> Option<u64> {
    let account = current_user();
    if account.is_none() {
        toast("Couldn't tell which account is signed in");
    }
    account
}

pub async fn save_log() {
    let (Some(_busy), Some(account)) = (Busy::start(), account()) else {
        return;
    };
    bound(account).await;
    let Kept { count, json, .. } = rows_to_share(account).await;
    if count == 0 {
        toast("The log is empty");
        return;
    }
    let text = export(account, now(), &json);
    let Some(saved) = asked(&format!("{FILE}/save/{NAME}"), &text).await else {
        return;
    };
    let name = saved.get("saved").and_then(|name| name.text());
    let ending = if count == 1 { "" } else { "s" };
    toast(&format!(
        "Saved {count} message{ending} to {}",
        name.unwrap_or_default()
    ));
}

pub async fn read_log() {
    let (Some(_busy), Some(account)) = (Busy::start(), account()) else {
        return;
    };
    let Some(log) = asked(&format!("{FILE}/open"), "true").await else {
        return;
    };
    let owner = log.get("account").and_then(|owner| owner.unsigned());
    if owner.is_some_and(|owner| owner != account) {
        toast("That log belongs to another account");
        return;
    }
    bound(account).await;
    let options = Options::load();
    let mut read = Read::default();
    let mut found = Vec::new();
    let mut ids = HashSet::new();
    loop {
        let Some(piece) = answer().await else {
            toast("The rest of that file can't be read");
            return;
        };
        if piece.kind() != Kind::Array {
            break;
        }
        for (index, item) in piece.items().into_iter().enumerate() {
            if index % LOAD_SLICE == 0 {
                sleep(0).await;
            }
            let Some(row) = row(item, now()) else {
                read.broken += 1;
                continue;
            };
            if !ids.insert(row.id) {
                continue;
            }
            let (id, bytes) = (row.id, row.to_json().len() + 1);
            let at = last_at(row.deleted_at, &row.changes);
            match restored_row(row, account, &options) {
                Some(entry) => found.push(Found {
                    id,
                    size: Size {
                        at,
                        bytes,
                        bot: entry.by_bot(),
                    },
                    entry,
                }),
                None => read.left_out += 1,
            }
        }
        if found.len() > 2 * CAPS.rows {
            read.left_out += newest(&mut found, CAPS, 0);
        }
    }
    add(found, &mut read, account, &options).await;
    toast(&told(&read));
    if read.added > 0 {
        changed();
        redraw(None);
        window::refresh().await;
    }
}

fn newest(found: &mut Vec<Found>, caps: Caps, cutoff: u64) -> usize {
    let before = found.len();
    let sizes = found.iter().map(|found| found.size).collect::<Vec<_>>();
    let kept = keep(&sizes, &caps, cutoff)
        .into_iter()
        .collect::<HashSet<_>>();
    let mut at = 0;
    found.retain(|_| {
        at += 1;
        kept.contains(&(at - 1))
    });
    before - found.len()
}

async fn add(mut found: Vec<Found>, read: &mut Read, account: u64, options: &Options) {
    let Kept { count, json, .. } = kept_rows(account, options).await;
    if current_user() != Some(account) {
        read.left_out += found.len();
        return;
    }
    STATE.with_borrow_mut(|state| {
        found.retain_mut(|row| {
            let Some(existing) = state.seen.get_mut(&row.id) else {
                return true;
            };
            if !has_history(existing) {
                row.entry.deleted_at = row.entry.deleted_at.filter(|_| existing.message.is_none());
                return true;
            }
            read.known += 1;
            false
        });
    });
    let gone = |row: &Found| has_history(&row.entry);
    let before = found.len();
    found.retain(gone);
    read.left_out += before - found.len();
    let room = Caps {
        rows: CAPS.rows.saturating_sub(count),
        bytes: CAPS.bytes.saturating_sub(json.len() + 1),
    };
    read.left_out += newest(&mut found, room, cutoff(options));
    found.sort_by_key(|row| Reverse(row.size.at));
    STATE.with_borrow_mut(|state| {
        for Found { id, entry, .. } in found {
            if state.seen.len() >= LIMIT && !state.seen.contains_key(&id) {
                state.evict();
            }
            match state.seen.get_mut(&id) {
                Some(existing) => merge(existing, entry),
                None => {
                    state.seen.insert(id, entry);
                }
            }
            read.added += 1;
        }
    });
}

fn row(item: Json, now: u64) -> Option<SavedRow> {
    let foreign = item
        .get("message")
        .filter(|message| message.kind() == Kind::Object);
    let mut row = match foreign {
        Some(message) => foreign_row(&item, &message)?,
        None => SavedRow::from_json(item)?,
    };
    if !sane(row.id, now) || row.channel.is_none() {
        return None;
    }
    row.content = clipped(&row.content).to_owned();
    row.attachments.truncate(AT_MOST);
    for file in &mut row.attachments {
        file.filename = plain_name(&file.filename);
    }
    row.changes.retain(|change| (1..=now).contains(&change.at));
    row.changes.sort_by_key(|change| change.at);
    let extra = row.changes.len().saturating_sub(CHANGES_LIMIT);
    row.changes.drain(..extra);
    for change in &mut row.changes {
        change.text = clipped(&change.text).to_owned();
        change.since = change.since.filter(|since| *since <= change.at);
    }
    row.deleted_at = row
        .deleted_at
        .map(|at| at.clamp(written_at(row.id).min(now), now));
    if row.deleted_at.is_none() && row.changes.is_empty() {
        return None;
    }
    row.message = row
        .message
        .as_deref()
        .and_then(Json::parse)
        .and_then(|message| snapshot(&message, true));
    Some(row)
}

fn foreign_row(item: &Json, message: &Json) -> Option<SavedRow> {
    let id = message.get("id")?.unsigned()?;
    let author = message.get("author");
    let text = |key: &str| message.get(key).and_then(|value| value.text());
    let deleted = message
        .get("deleted")
        .and_then(|deleted| deleted.boolean())
        .unwrap_or(false)
        || item
            .get("status")
            .and_then(|status| status.text())
            .is_some_and(|status| status == "DELETED" || status == "GHOST_PINGED");
    Some(SavedRow {
        id,
        content: text("content").unwrap_or_default(),
        attachments: items(message, "attachments")
            .iter()
            .filter_map(|file| {
                Some(AttachmentData {
                    id: file.get("id")?.unsigned()?,
                    filename: file.get("filename")?.text()?,
                })
            })
            .collect(),
        changes: items(message, "editHistory")
            .iter()
            .filter_map(|edit| {
                Some(Change {
                    text: edit.get("content")?.text()?,
                    removed: false,
                    at: instant(&edit.get("timestamp")?.text()?)?,
                    since: None,
                })
            })
            .collect(),
        deleted_at: deleted.then(|| {
            text("deletedTimestamp")
                .and_then(|at| instant(&at))
                .unwrap_or_else(|| written_at(id))
        }),
        channel: number(message, &["channel_id"]),
        guild: number(message, &["guild_id", "guildId"]),
        author: author.as_ref().and_then(|author| number(author, &["id"])),
        bot: author
            .as_ref()
            .and_then(|author| author.get("bot"))
            .and_then(|bot| bot.boolean()),
        message: Some(message.to_text()),
        owner: None,
    })
}

fn number(value: &Json, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|key| value.get(key)?.unsigned())
}

fn string(value: &Json, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| value.get(key)?.text())
}

struct Object(String);

impl Object {
    fn new() -> Self {
        Self("{".to_owned())
    }

    fn put(&mut self, key: &str, json: &str) {
        if self.0.len() > 1 {
            self.0.push(',');
        }
        key.write_json(&mut self.0);
        self.0.push(':');
        self.0.push_str(json);
    }

    fn text(&mut self, key: &str, value: &str) {
        self.put(key, &value.to_json());
    }

    fn id(&mut self, key: &str, id: Option<u64>) {
        if let Some(id) = id {
            self.text(key, &id.to_string());
        }
    }

    fn done(mut self) -> String {
        self.0.push('}');
        self.0
    }
}

fn joined(values: impl Iterator<Item = String>) -> String {
    format!("[{}]", values.collect::<Vec<_>>().join(","))
}

fn snapshot(message: &Json, answers: bool) -> Option<String> {
    let mut out = Object::new();
    let stamp = |keys: &[&str]| string(message, keys).and_then(|at| copied(&at));
    out.id("id", Some(number(message, &["id"])?));
    out.id("channel_id", Some(number(message, &["channel_id"])?));
    out.id("guild_id", number(message, &["guild_id", "guildId"]));
    out.id("webhook_id", number(message, &["webhook_id", "webhookId"]));
    out.put("author", &person(&message.get("author")?)?);
    out.text("timestamp", &stamp(&["timestamp"])?);
    match stamp(&["edited_timestamp", "editedTimestamp"]) {
        Some(at) => out.text("edited_timestamp", &at),
        None => out.put("edited_timestamp", "null"),
    }
    let content = string(message, &["content"]).unwrap_or_default();
    out.text("content", clipped(&content));
    let files = items(message, "attachments");
    out.put(
        "attachments",
        &joined(files.iter().take(AT_MOST).filter_map(file)),
    );
    let mentions = items(message, "mentions");
    out.put(
        "mentions",
        &joined(mentions.iter().take(PEOPLE).filter_map(person)),
    );
    out.put("embeds", "[]");
    out.put("mention_roles", "[]");
    let everyone = ["mention_everyone", "mentionEveryone"]
        .iter()
        .any(|key| message.get(key).and_then(|value| value.boolean()) == Some(true));
    out.put("mention_everyone", if everyone { "true" } else { "false" });
    for key in ["tts", "pinned"] {
        out.put(key, "false");
    }
    let mut kind = number(message, &["type"])
        .filter(|kind| CHAT_TYPES.contains(kind))
        .unwrap_or(0);
    if kind == REPLY {
        let quoted = message
            .get("referenced_message")
            .filter(|_| answers)
            .and_then(|quoted| Some((number(&quoted, &["id"])?, snapshot(&quoted, false)?)));
        if let Some((id, quoted)) = quoted {
            let mut reference = Object::new();
            reference.id("message_id", Some(id));
            reference.id("channel_id", number(message, &["channel_id"]));
            reference.id("guild_id", number(message, &["guild_id", "guildId"]));
            out.put("message_reference", &reference.done());
            out.put("referenced_message", &quoted);
        } else {
            kind = 0;
        }
    }
    out.put("type", &kind.to_string());
    Some(out.done())
}

fn person(user: &Json) -> Option<String> {
    let mut out = Object::new();
    out.id("id", Some(number(user, &["id"])?));
    out.text("username", &plain_name(&string(user, &["username"])?));
    match string(user, &["global_name", "globalName"]) {
        Some(name) => out.text("global_name", &plain_name(&name)),
        None => out.put("global_name", "null"),
    }
    out.text("discriminator", "0");
    let avatar = string(user, &["avatar"]).filter(|hash| {
        (1..=64).contains(&hash.len())
            && hash
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    });
    match avatar {
        Some(hash) => out.text("avatar", &hash),
        None => out.put("avatar", "null"),
    }
    let bot = user.get("bot").and_then(|bot| bot.boolean());
    out.put("bot", if bot == Some(true) { "true" } else { "false" });
    Some(out.done())
}

fn file(file: &Json) -> Option<String> {
    let address = |keys: &[&str]| {
        keys.iter()
            .filter_map(|key| file.get(key)?.text())
            .find(|address| discord_file(address))
    };
    let mut out = Object::new();
    out.id("id", Some(number(file, &["id"])?));
    out.text("filename", &plain_name(&string(file, &["filename"])?));
    let url = address(&["url", "oldUrl"])?;
    out.text("url", &url);
    out.text(
        "proxy_url",
        &address(&["proxy_url", "oldProxyUrl"]).unwrap_or(url),
    );
    out.put("size", &number(file, &["size"]).unwrap_or(0).to_string());
    if let (Some(width), Some(height)) = (number(file, &["width"]), number(file, &["height"]))
        && [width, height]
            .iter()
            .all(|side| (1..=16_384).contains(side))
    {
        out.put("width", &width.to_string());
        out.put("height", &height.to_string());
    }
    let kind = string(file, &["content_type"]).filter(|kind| {
        kind.len() <= 64
            && kind
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"/-+.;= ".contains(&byte))
    });
    if let Some(kind) = kind {
        out.text("content_type", &kind);
    }
    Some(out.done())
}
