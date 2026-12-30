use crate::{LONGEST_FILE, Line, Lyrics, MOST_LINES, MOST_UNITS, Timing, Unit, clean, rushed};

const PAUSE: u32 = 60;
const STRAYS: u32 = 250;
const BROKEN: usize = 33;

fn quoted(text: &str) -> Option<String> {
    let mut letters = text.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(letter) = letters.next() {
        if letter == '"' {
            return None;
        }
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        let digits = match letters.next()? {
            'n' | 't' | 'r' => {
                out.push(' ');
                continue;
            }
            '0' => continue,
            '_' => {
                out.push('\u{A0}');
                continue;
            }
            'x' => 2,
            'u' => 4,
            'U' => 8,
            plain @ ('"' | '\\' | '/' | ' ') => {
                out.push(plain);
                continue;
            }
            _ => return None,
        };
        let code = letters.by_ref().take(digits).collect::<String>();
        out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
    }
    Some(out)
}

fn scalar(text: &str) -> Option<String> {
    let text = text.trim_end();
    if text.starts_with('"') {
        return quoted(text);
    }
    if let Some(inside) = text.strip_prefix('\'') {
        let inside = inside.strip_suffix('\'')?;
        return (!inside.replace("''", "").contains('\'')).then(|| inside.replace("''", "'"));
    }
    let special = text.starts_with(['&', '*', '|', '>', '!', '{', '[', '%', '@', '`', '#']);
    (!special && !text.contains(": ") && !text.contains(" #")).then(|| text.to_owned())
}

struct Entry {
    depth: usize,
    begins: bool,
    key: String,
    value: String,
}

fn entry(line: &str) -> Option<Entry> {
    let inside = line.trim_start_matches(' ');
    let mut depth = line.len() - inside.len();
    let begins = inside.starts_with("- ");
    let inside = inside.strip_prefix("- ").unwrap_or(inside);
    depth += if begins { 2 } else { 0 };
    let (key, value) = inside.split_once(':')?;
    let named = !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    let value = value
        .strip_prefix(' ')
        .or_else(|| value.is_empty().then_some(""))?;
    named.then(|| Entry {
        depth,
        begins,
        key: key.to_owned(),
        value: value.to_owned(),
    })
}

fn set(unit: &mut Unit, entry: &Entry) -> Option<()> {
    match entry.key.as_str() {
        "text" => unit.text = scalar(&entry.value)?,
        "start_ms" => unit.start = entry.value.trim().parse().ok()?,
        "end_ms" => unit.end = entry.value.trim().parse().ok()?,
        _ => {}
    }
    Some(())
}

fn timed_line(line: &Unit, words: Vec<Unit>, knows_ends: bool) -> Line {
    let count = words.len();
    let next = words
        .iter()
        .skip(1)
        .map(|word| word.start)
        .collect::<Vec<_>>();
    let mut units = words
        .into_iter()
        .enumerate()
        .map(|(at, word)| {
            let after = next.get(at);
            let end = if word.end > word.start {
                word.end
            } else {
                after.copied().unwrap_or(word.start)
            };
            Unit {
                text: clean(&word.text).trim().to_owned(),
                start: word.start,
                end: end.max(word.start),
                end_known: knows_ends && at + 1 < count,
                joined: word.joined,
            }
        })
        .collect::<Vec<_>>();
    if units.is_empty() {
        units.push(Unit {
            text: clean(&line.text).trim().to_owned(),
            start: line.start,
            end: line.end.max(line.start),
            ..Unit::default()
        });
    }
    Line {
        start: line.start,
        end: line.end,
        units,
        ..Line::default()
    }
}

pub fn read(text: &str) -> Option<Lyrics> {
    if text.len() > LONGEST_FILE {
        return None;
    }
    let mut raw: Vec<(Unit, Vec<Unit>)> = Vec::new();
    let mut inside = false;
    let mut depth = 0;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if !line.starts_with([' ', '-']) {
            if let Some(version) = line.strip_prefix("version: ")
                && scalar(version).as_deref() != Some("1.0")
            {
                return None;
            }
            inside = line.trim_end() == "lines:";
            continue;
        }
        if !inside {
            continue;
        }
        let entry = entry(line)?;
        if raw.is_empty() {
            depth = entry.depth;
        }
        if entry.begins && entry.depth == depth {
            if raw.len() >= MOST_LINES {
                return None;
            }
            raw.push((Unit::default(), Vec::new()));
        }
        let (line, words) = raw.last_mut()?;
        if entry.depth == depth {
            set(line, &entry)?;
            continue;
        }
        if entry.begins {
            if words.len() >= MOST_UNITS {
                return None;
            }
            words.push(Unit::default());
        }
        set(words.last_mut()?, &entry)?;
    }
    for (_, words) in &mut raw {
        for at in 1..words.len() {
            words[at - 1].joined =
                !words[at - 1].text.ends_with(' ') && !words[at].text.starts_with(' ');
        }
    }
    let mut strays = raw
        .iter()
        .filter(|(_, words)| words.len() > 1)
        .map(|(line, words)| words[0].start.abs_diff(line.start))
        .collect::<Vec<_>>();
    strays.sort_unstable();
    let astray = strays.get(strays.len() / 2).is_some_and(|by| *by > STRAYS);
    if astray || rushed(raw.iter().map(|(_, words)| words.as_slice())) > BROKEN {
        for (_, words) in &mut raw {
            words.clear();
        }
    }
    let knows_ends = raw.iter().any(|(_, words)| {
        words
            .windows(2)
            .any(|pair| pair[0].end > 0 && pair[0].end.saturating_add(PAUSE) < pair[1].start)
    });
    let timed = raw.iter().any(|(_, words)| words.len() > 1);
    let lines = raw
        .into_iter()
        .map(|(line, words)| timed_line(&line, words, knows_ends))
        .collect();
    Lyrics {
        timing: if timed { Timing::Units } else { Timing::Lines },
        lines,
    }
    .settled()
    .filter(|lyrics| lyrics.lines.iter().any(|line| line.start > 0))
}
