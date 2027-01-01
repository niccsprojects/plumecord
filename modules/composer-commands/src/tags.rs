pub const MANAGE: &str = "tags";
pub const EPHEMERAL: &str = "ephemeral";
pub const LONGEST_NAME: usize = 32;
pub const MOST_ARGUMENTS: usize = 24;
const LISTED: usize = 72;
const LONGEST_LINE: usize = 70;
const DISCORDS_OWN: [&str; 17] = [
    "ban",
    "gif",
    "kick",
    "leave",
    "me",
    "msg",
    "nick",
    "roll-dice",
    "schedule",
    "shrug",
    "spoiler",
    "sticker",
    "tableflip",
    "thread",
    "timeout",
    "tts",
    "unflip",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedTag {
    pub name: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argument {
    pub name: String,
    pub default: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub stops: bool,
}

enum Piece<'a> {
    Text(&'a str),
    Slot {
        raw: &'a str,
        name: String,
        default: Option<&'a str>,
    },
}

#[must_use]
pub fn clean(name: &str) -> String {
    name.trim()
        .trim_start_matches('/')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

fn slot(inner: &str) -> (String, Option<&str>) {
    let mut parts = inner.split('=').map(str::trim);
    let name = parts.next().unwrap_or_default();
    let name = name.split_whitespace().collect::<Vec<_>>().join("-");
    (
        name.to_lowercase().chars().take(LONGEST_NAME).collect(),
        parts.next(),
    )
}

fn inner_end(inner: &str) -> Option<usize> {
    let first = inner.chars().next()?.len_utf8();
    let end = first + inner[first..].find("}}")?;
    (!inner[..end].contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some(end)
}

fn pieces(message: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let mut rest = message;
    let mut from = 0;
    while let Some(open) = rest[from..].find("{{").map(|at| from + at) {
        let start = open + 2;
        let Some(end) = inner_end(&rest[start..]).map(|end| start + end) else {
            from = open + 1;
            continue;
        };
        let (name, default) = slot(&rest[start..end]);
        found.push(Piece::Text(&rest[..open]));
        found.push(Piece::Slot {
            raw: &rest[open..end + 2],
            name,
            default,
        });
        rest = &rest[end + 2..];
        from = 0;
    }
    found.push(Piece::Text(rest));
    found
}

#[must_use]
pub fn arguments(message: &str) -> Vec<Argument> {
    let mut found = Vec::<Argument>::new();
    for piece in pieces(message) {
        if let Piece::Slot { name, default, .. } = piece
            && !name.is_empty()
            && !found.iter().any(|argument| argument.name == name)
        {
            found.push(Argument {
                name,
                default: default.map(str::to_owned),
            });
        }
    }
    found
}

#[must_use]
pub fn fill(message: &str, values: &[(String, String)]) -> String {
    pieces(message)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Slot { raw, name, default } => values
                .iter()
                .find(|(given, _)| *given == name)
                .map(|(_, value)| value.as_str())
                .or(default)
                .unwrap_or(raw),
        })
        .collect::<String>()
        .replace("\\n", "\n")
}

#[must_use]
pub fn about(message: &str) -> String {
    let text = pieces(message)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.to_owned(),
            Piece::Slot { name, default, .. } => default.map_or(name, str::to_owned),
        })
        .collect::<String>();
    short(&text)
}

#[must_use]
pub fn short(text: &str) -> String {
    let text = text.replace("\\n", " ");
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LONGEST_LINE {
        return line;
    }
    let start = line.chars().take(LONGEST_LINE).collect::<String>();
    format!("{}…", start.trim_end())
}

#[must_use]
pub fn notice(
    tags: &[SavedTag],
    editing: Option<&str>,
    name: &str,
    message: &str,
) -> Option<Notice> {
    let name = clean(name);
    let stop = |text: String| Some(Notice { text, stops: true });
    let arguments = arguments(message);
    if arguments.iter().any(|argument| argument.name == EPHEMERAL) {
        return stop(format!(
            "The argument name \"{EPHEMERAL}\" is reserved and cannot be used"
        ));
    }
    if arguments.len() > MOST_ARGUMENTS {
        return stop(format!(
            "A command takes at most {MOST_ARGUMENTS} arguments"
        ));
    }
    if name == MANAGE {
        return stop(format!("/{MANAGE} manages your tags, pick another name"));
    }
    if DISCORDS_OWN.contains(&name.as_str()) {
        return stop(format!("Discord has its own /{name}, pick another name"));
    }
    if name.chars().count() > LONGEST_NAME {
        return stop(format!("A name takes at most {LONGEST_NAME} characters"));
    }
    if editing != Some(name.as_str()) && tags.iter().any(|tag| tag.name == name) {
        return Some(Notice {
            text: format!("A tag with the name \"{name}\" already exists and will be overwritten"),
            stops: false,
        });
    }
    None
}

#[must_use]
pub fn can_run(tag: &SavedTag) -> bool {
    !tag.name.is_empty()
        && !tag.message.is_empty()
        && notice(&[], None, &tag.name, &tag.message).is_none()
}

pub fn put(tags: &mut Vec<SavedTag>, editing: Option<&str>, tag: SavedTag) {
    if let Some(old) = editing.filter(|old| *old != tag.name) {
        tags.retain(|held| held.name != old);
    }
    match tags.iter_mut().find(|held| held.name == tag.name) {
        Some(held) => *held = tag,
        None => tags.push(tag),
    }
}

pub fn join(tags: &mut Vec<SavedTag>, brought: Vec<SavedTag>) -> usize {
    let mut left = 0;
    for mut tag in brought {
        tag.name = clean(&tag.name);
        if !can_run(&tag) {
            left += 1;
        } else if !tags.iter().any(|held| held.name == tag.name) {
            tags.push(tag);
        }
    }
    left
}

#[must_use]
pub fn listed(tags: &[SavedTag], code: &str) -> String {
    if tags.is_empty() {
        return format!("There are no tags yet, use {code}/tags create{code} to make one");
    }
    tags.iter()
        .map(|tag| {
            let start = tag.message.chars().take(LISTED).collect::<String>();
            let more = if start.len() < tag.message.len() {
                "..."
            } else {
                ""
            };
            let start = start.replace("\\n", " ").replace('\n', " ");
            format!("{code}{}{code}: {start}{more}", tag.name)
        })
        .collect::<Vec<_>>()
        .join("\n")
}
