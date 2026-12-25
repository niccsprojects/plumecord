use crate::diffs;
use crate::entries::{Change, Entry};
use crate::options::{INLINE_EDITS, SEPARATED_DIFFS, switch};
use crate::sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use crate::sunbird::plugin::ui::{Piece, Rendered};
use crate::{looks, times, versions};

pub const RED: u32 = 0xFFF2_3F43;
const MUTED_RED: u32 = 0xB3F2_3F43;

const BODY_FIELDS: [&str; 8] = [
    "content",
    "attachments",
    "embeds",
    "sticker_items",
    "stickers",
    "components",
    "poll",
    "message_snapshots",
];

pub const CHAT_TYPES: [u64; 4] = [0, 19, 20, 23];
const LOADING: u64 = 1 << 7;
const NOT_KEPT: &str = "Content not kept";

fn clock(at: u64) -> String {
    times::shown_ms(at, times::TimeStyle::Clock)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\*_~|`<>[]#-:@".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn after(text: &str, note: &str) -> String {
    let last = text.lines().last().unwrap_or_default().trim();
    if last.starts_with('#') || last.starts_with("-# ") || last.ends_with("```") {
        format!("{text}\n{note}")
    } else {
        format!("{text} {note}")
    }
}

fn whole(change: &Change, text: &str) -> String {
    let at = change.at / 1000;
    if text.trim().is_empty() {
        format!("(empty) (edited <t:{at}:t>)")
    } else {
        after(text, &format!("(edited <t:{at}:t>)"))
    }
}

fn history_markup(id: u64, entry: &Entry) -> String {
    let inline = switch(INLINE_EDITS);
    let compare = inline && versions::compared(id);
    let first = entry.changes.iter().position(|change| !change.removed);
    let ends = first
        .filter(|_| compare && switch(SEPARATED_DIFFS))
        .and_then(|first| diffs::apart(&entry.changes[first].text, &entry.content));
    entry
        .changes
        .iter()
        .enumerate()
        .filter_map(|(index, change)| {
            if change.removed {
                let at = change.at / 1000;
                return Some(format!("Removed {} · <t:{at}:t>", escape(&change.text)));
            }
            if !inline {
                return None;
            }
            if let Some((before, now)) = &ends {
                return (first == Some(index)).then(|| format!("{}\n{now}", whole(change, before)));
            }
            let next = entry.changes[index + 1..]
                .iter()
                .find(|later| !later.removed)
                .map_or(&entry.content, |later| &later.text);
            let marked = compare.then(|| diffs::merged(&change.text, next)).flatten();
            Some(whole(change, marked.as_ref().unwrap_or(&change.text)))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn render_history(id: u64, entry: &Entry) -> Option<Rendered> {
    let text = history_markup(id, entry);
    (!text.is_empty()).then(|| Rendered {
        pieces: vec![Piece {
            text,
            color: entry.deleted_at.is_some().then_some(RED),
            icons: Vec::new(),
        }],
        tint: None,
    })
}

fn body_lost(snapshot: &str) -> bool {
    let Some(message) = Json::parse(snapshot) else {
        return false;
    };
    let number = |key: &str| message.get(key).and_then(|value| value.unsigned());
    let shown = |value: Json| match value.kind() {
        JsonKind::Null => false,
        JsonKind::Array => !value.items().is_empty(),
        JsonKind::Text => value.text().is_some_and(|text| !text.trim().is_empty()),
        _ => true,
    };
    CHAT_TYPES.contains(&number("type").unwrap_or(0))
        && number("flags").unwrap_or(0) & LOADING == 0
        && !message
            .fields(&BODY_FIELDS.map(str::to_owned))
            .into_iter()
            .flatten()
            .any(shown)
}

pub fn render_deleted(id: u64, entry: &Entry) -> Option<Rendered> {
    let pieces = if entry.message.as_deref().is_some_and(body_lost) {
        vec![Piece {
            text: NOT_KEPT.to_owned(),
            color: Some(MUTED_RED),
            icons: Vec::new(),
        }]
    } else {
        Vec::new()
    };
    let tint = looks::tint(id);
    (tint.is_some() || !pieces.is_empty()).then_some(Rendered { pieces, tint })
}

pub fn render_deleted_at(at: u64) -> Rendered {
    Rendered {
        pieces: vec![Piece {
            text: format!("deleted {}", clock(at)),
            color: Some(MUTED_RED),
            icons: Vec::new(),
        }],
        tint: None,
    }
}
