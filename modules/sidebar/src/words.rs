use plumecord_sdk::readable;

use crate::json::{flag, items, text, unsigned};
use crate::sunbird::plugin::json::Value as Json;

const LONGEST: usize = 120;
const EPHEMERAL: u64 = 1 << 6;
const VOICE: u64 = 1 << 13;
const FORWARD: u64 = 1;
const GIFS: [&str; 3] = ["tenor.com/", "giphy.com/", "klipy.com/"];

const NAMED: u64 = 4;
const PICTURED: u64 = 5;
const PINNED: u64 = 6;
const ADDED: u64 = 1;
const REMOVED: u64 = 2;
const CALL: u64 = 3;
const WRITTEN: [u64; 4] = [0, 19, 20, 23];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub id: u64,
    pub author: u64,
    pub bot: bool,
    pub written: bool,
    pub name: String,
    text: String,
    call: bool,
}

impl Said {
    pub fn of(message: &Json, me: u64) -> Option<Self> {
        if unsigned(message, "flags").unwrap_or_default() & EPHEMERAL != 0 {
            return None;
        }
        let id = unsigned(message, "id")?;
        let author = message.get("author")?;
        let by = unsigned(&author, "id")?;
        let kind = unsigned(message, "type").unwrap_or_default();
        let written = WRITTEN.contains(&kind);
        let text = if written {
            content(message).unwrap_or_else(|| "Message".to_owned())
        } else {
            happened(message, kind, by, me)?
        };
        Some(Self {
            id,
            author: by,
            bot: flag(&author, "bot")
                || flag(&author, "system")
                || message.get("webhook_id").is_some(),
            written,
            name: name(&author)?,
            text,
            call: kind == CALL,
        })
    }

    pub fn line(&self, me: u64, group: bool, blocked: bool) -> String {
        if blocked {
            return "Hidden message".to_owned();
        }
        if self.call {
            return self.text.clone();
        }
        let who = match (self.author == me, group) {
            (true, _) => "You",
            (false, true) => &self.name,
            (false, false) if self.written => return self.text.clone(),
            (false, false) => return capital(&self.text),
        };
        let between = if self.written { ": " } else { " " };
        format!("{who}{between}{}", self.text)
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn name(user: &Json) -> Option<String> {
    text(user, "global_name").or_else(|| text(user, "username"))
}

fn happened(message: &Json, kind: u64, by: u64, me: u64) -> Option<String> {
    Some(match kind {
        ADDED | REMOVED => {
            let person = items(message, "mentions").into_iter().next()?;
            let own = unsigned(&person, "id") == Some(by);
            if own && kind == REMOVED {
                return Some("left".to_owned());
            }
            let done = if kind == ADDED { "added" } else { "removed" };
            format!("{done} {}", name(&person)?)
        }
        CALL => {
            let call = message.get("call")?;
            let joined = items(&call, "participants")
                .iter()
                .any(|person| person.unsigned() == Some(me));
            let missed = by != me && !joined && text(&call, "ended_timestamp").is_some();
            if missed { "Missed call" } else { "Call" }.to_owned()
        }
        NAMED => "changed the name".to_owned(),
        PICTURED => "changed the picture".to_owned(),
        PINNED => "pinned a message".to_owned(),
        _ => return None,
    })
}

fn content(message: &Json) -> Option<String> {
    if let Some(content) = text(message, "content") {
        if is_gif(&content) {
            return Some("GIF".to_owned());
        }
        let names = items(message, "mentions")
            .iter()
            .filter_map(|user| Some((unsigned(user, "id")?, name(user)?)))
            .collect::<Vec<_>>();
        let words = plain(&readable(&content, &names));
        if !words.is_empty() {
            return Some(words);
        }
    }
    let forwarded = message
        .get("message_reference")
        .and_then(|from| unsigned(&from, "type"))
        == Some(FORWARD);
    if forwarded {
        return Some("Forwarded message".to_owned());
    }
    if unsigned(message, "flags").unwrap_or_default() & VOICE != 0 {
        return Some("Voice message".to_owned());
    }
    if let Some(files) = files(&items(message, "attachments")) {
        return Some(files);
    }
    if !items(message, "sticker_items").is_empty() {
        return Some("Sticker".to_owned());
    }
    if let Some(poll) = message.get("poll") {
        let question = poll
            .get("question")
            .and_then(|question| text(&question, "text"))
            .map(|question| plain(&question))
            .filter(|question| !question.is_empty());
        return Some(question.map_or_else(
            || "Poll".to_owned(),
            |question| shortened(&format!("Poll, {question}")),
        ));
    }
    items(message, "embeds")
        .iter()
        .find_map(|embed| text(embed, "title").or_else(|| text(embed, "description")))
        .map(|title| plain(&readable(&title, &[])))
        .filter(|title| !title.is_empty())
}

fn is_gif(content: &str) -> bool {
    let link = content.trim();
    let Some(address) = link.strip_prefix("https://") else {
        return false;
    };
    let path = address.split(['?', '#']).next().unwrap_or_default();
    !link.contains(char::is_whitespace)
        && (path.to_ascii_lowercase().ends_with(".gif")
            || GIFS.iter().any(|site| {
                address
                    .strip_prefix("www.")
                    .unwrap_or(address)
                    .starts_with(site)
            }))
}

fn files(files: &[Json]) -> Option<String> {
    let kinds = files
        .iter()
        .map(|file| {
            let kind = text(file, "content_type").unwrap_or_default();
            match kind.split('/').next() {
                Some("image") if kind == "image/gif" => ("GIF", "GIFs"),
                Some("image") => ("Photo", "photos"),
                Some("video") => ("Video", "videos"),
                _ => ("File", "files"),
            }
        })
        .collect::<Vec<_>>();
    let &(one, many) = kinds.first()?;
    if let [file] = files {
        let named = text(file, "filename").filter(|_| one == "File");
        return Some(named.map_or_else(|| one.to_owned(), |name| shortened(&name)));
    }
    let many = if kinds.iter().all(|kind| kind.0 == one) {
        many
    } else {
        "files"
    };
    Some(format!("{} {many}", files.len()))
}

fn plain(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let line = line.trim();
        let line = line
            .strip_prefix("```")
            .map_or(line, |rest| if rest.contains(' ') { rest } else { "" });
        let line = ["### ", "## ", "# ", "-# ", ">>> ", "> "]
            .iter()
            .find_map(|mark| line.strip_prefix(mark))
            .unwrap_or(line);
        let line = links(line);
        for word in line.split_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
        if out.len() > LONGEST * 8 {
            break;
        }
    }
    for mark in ["```", "**", "~~", "__", "`"] {
        out = unpaired(&out, mark);
    }
    shortened(out.trim())
}

fn unpaired(text: &str, mark: &str) -> String {
    let count = text.matches(mark).count();
    text.replacen(mark, "", count - count % 2)
}

fn links(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("](http") {
        let open = rest[..at].rfind('[');
        let close = rest[at..].find(')');
        let (Some(open), Some(close)) = (open, close) else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..at]);
        rest = &rest[at + close + 1..];
    }
    out.push_str(rest);
    out
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= LONGEST {
        return text.to_owned();
    }
    let mut short = text.chars().take(LONGEST - 1).collect::<String>();
    short.push('…');
    short
}
