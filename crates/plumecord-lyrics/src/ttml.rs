use std::collections::HashMap;

use crate::{LONGEST_FILE, Line, Lyrics, MOST_LINES, MOST_UNITS, Timing, Unit, Voice, clean};

const DEEPEST: usize = 32;
const MOST_GROUPS: usize = 32;
const LONGEST_LATIN: usize = 2_000;
const ENDS: char = '\u{1}';

enum Token<'a> {
    Open(&'a str, &'a str, bool),
    Close,
    Text(String),
}

fn plain(text: &str) -> Option<String> {
    let mut parts = text.split('&');
    let mut out = parts.next()?.to_owned();
    for part in parts {
        let (name, rest) = part.split_once(';')?;
        let letter = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = name.strip_prefix('#')?;
                let code = code.strip_prefix('x').map_or_else(
                    || code.parse().ok(),
                    |code| u32::from_str_radix(code, 16).ok(),
                );
                char::from_u32(code?)?
            }
        };
        out.push(letter);
        out.push_str(rest);
    }
    Some(out)
}

#[expect(clippy::option_option, reason = "broken, or at the end, or a token")]
fn next<'a>(rest: &mut &'a str) -> Option<Option<Token<'a>>> {
    loop {
        let Some(inside) = rest.strip_prefix('<') else {
            if rest.is_empty() {
                return Some(None);
            }
            let (text, after) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
            *rest = after;
            return Some(Some(Token::Text(plain(text)?)));
        };
        if let Some(comment) = inside.strip_prefix("!--") {
            *rest = comment.split_once("-->")?.1;
            continue;
        }
        if let Some(note) = inside.strip_prefix('?') {
            *rest = note.split_once("?>")?.1;
            continue;
        }
        if let Some(raw) = inside.strip_prefix("![CDATA[") {
            let (text, after) = raw.split_once("]]>")?;
            *rest = after;
            return Some(Some(Token::Text(text.to_owned())));
        }
        if inside.starts_with('!') {
            return None;
        }
        let mut quote = None;
        let end = inside.find(|letter| {
            match quote {
                Some(open) if open == letter => quote = None,
                None if matches!(letter, '"' | '\'') => quote = Some(letter),
                None => return letter == '>',
                Some(_) => {}
            }
            false
        })?;
        let (tag, after) = (&inside[..end], &inside[end + 1..]);
        *rest = after;
        if tag.starts_with('/') {
            return Some(Some(Token::Close));
        }
        let (tag, closed) = tag
            .strip_suffix('/')
            .map_or((tag, false), |tag| (tag, true));
        let (name, given) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        return Some(Some(Token::Open(local(name), given, closed)));
    }
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn given(mut attributes: &str, wanted: &str) -> Option<String> {
    while let Some((name, rest)) = attributes.split_once('=') {
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, after) = rest[1..].split_once(quote)?;
        if local(name.trim()) == wanted {
            return plain(value);
        }
        attributes = after;
    }
    None
}

fn time(text: &str) -> Option<u32> {
    let mut seconds = 0.0_f64;
    let parts = text.trim().trim_end_matches('s').split(':');
    for part in parts {
        let part = part
            .parse::<f64>()
            .ok()
            .filter(|part| (0.0..1.0e6).contains(part))?;
        seconds = seconds.mul_add(60.0, part);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "held under a day"
    )]
    (seconds < 86_400.0).then(|| (seconds * 1_000.0).round() as u32)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inside {
    Other,
    Line,
    Unit,
    Back,
    Latin,
    Listed,
    Unread,
}

#[derive(Default)]
struct Reading {
    line: Line,
    loose: String,
    latin: String,
    key: Option<String>,
    unit: Option<Unit>,
}

impl Reading {
    const fn row(&mut self, back: bool) -> &mut Vec<Unit> {
        if back {
            &mut self.line.back
        } else {
            &mut self.line.units
        }
    }

    fn text(&mut self, text: &str, back: bool) {
        if let Some(unit) = &mut self.unit {
            unit.text.push_str(text);
            return;
        }
        if text.contains(char::is_whitespace)
            && let Some(last) = self.row(back).last_mut()
        {
            last.joined = false;
        }
        if !back {
            self.loose.push_str(text);
        }
    }

    fn unit_ends(&mut self, back: bool) -> Option<()> {
        let mut unit = self.unit.take()?;
        let row = self.row(back);
        if row.len() >= MOST_UNITS {
            return None;
        }
        if unit.text.starts_with(char::is_whitespace)
            && let Some(last) = row.last_mut()
        {
            last.joined = false;
        }
        unit.joined = !unit.text.ends_with(char::is_whitespace);
        clean(&unit.text).trim().clone_into(&mut unit.text);
        if !unit.text.is_empty() {
            row.push(unit);
        }
        Some(())
    }

    fn done(mut self, listed: &HashMap<String, String>, spaced: bool) -> Line {
        let latin = if self.latin.is_empty() {
            self.key.as_ref().and_then(|key| listed.get(key))
        } else {
            Some(&self.latin)
        };
        self.line.latin = latin
            .map(|latin| {
                let words = if spaced {
                    clean(&latin.replace(ENDS, ""))
                } else {
                    clean(latin)
                };
                words.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .filter(|latin| !latin.is_empty());
        if self.line.units.is_empty() {
            self.line.units.push(Unit {
                text: clean(&self.loose).trim().to_owned(),
                start: self.line.start,
                end: self.line.end,
                ..Unit::default()
            });
        }
        let back = &mut self.line.back;
        if let Some(first) = back.first_mut() {
            first.text = first.text.trim_start_matches(['(', '（']).to_owned();
        }
        if let Some(last) = back.last_mut() {
            last.text = last.text.trim_end_matches([')', '）']).to_owned();
        }
        for units in [&mut self.line.units, &mut self.line.back] {
            if let Some(last) = units.last_mut() {
                last.joined = false;
            }
        }
        self.line
    }
}

#[expect(clippy::too_many_lines, reason = "one tag after the other")]
pub fn read(text: &str) -> Option<Lyrics> {
    if text.len() > LONGEST_FILE {
        return None;
    }
    let mut rest = text.trim_start_matches('\u{FEFF}');
    let mut stack = Vec::new();
    let mut lines = Vec::new();
    let mut now: Option<Reading> = None;
    let mut groups = Vec::new();
    let mut first: Option<String> = None;
    let mut timed = false;
    let mut listing = false;
    let mut listed: Option<(String, String)> = None;
    let mut latins = HashMap::new();
    let mut spaced = false;
    while let Some(token) = next(&mut rest)? {
        let back = stack.contains(&Inside::Back);
        let latin = stack.contains(&Inside::Latin);
        let unread = latin || stack.contains(&Inside::Unread);
        match token {
            Token::Open(name, attributes, closed) => {
                let given = |wanted| given(attributes, wanted);
                let at = |wanted| given(wanted).and_then(|text| time(&text));
                let role = given("role").unwrap_or_default();
                let mut inside = Inside::Other;
                if name == "transliteration" {
                    listing = true;
                } else if matches!(name, "p" | "body" | "translation") {
                    listing = false;
                }
                if name == "text" && listing && listed.is_none() {
                    if let Some(key) = given("for") {
                        inside = Inside::Listed;
                        listed = Some((key, String::new()));
                    }
                } else if name == "agent" && given("type").as_deref() == Some("group") {
                    let room = groups.len() < MOST_GROUPS;
                    groups.extend(given("id").filter(|_| room));
                } else if name == "p" && now.is_none() {
                    let agent = given("agent").unwrap_or_default();
                    let voice = if groups.contains(&agent) {
                        Voice::All
                    } else if *first.get_or_insert_with(|| agent.clone()) == agent {
                        Voice::First
                    } else {
                        Voice::Second
                    };
                    let start = at("begin").unwrap_or_default();
                    inside = Inside::Line;
                    now = Some(Reading {
                        key: given("key"),
                        line: Line {
                            start,
                            end: at("end").unwrap_or(start),
                            voice,
                            ..Line::default()
                        },
                        ..Reading::default()
                    });
                } else if let Some(reading) = &mut now {
                    if role == "x-bg" {
                        inside = Inside::Back;
                    } else if role == "x-roman" {
                        inside = Inside::Latin;
                    } else if !role.is_empty() || matches!(name, "rt" | "rp") {
                        inside = Inside::Unread;
                    } else if let Some(start) =
                        at("begin").filter(|_| reading.unit.is_none() && !unread)
                    {
                        let end = at("end").unwrap_or(start).max(start);
                        inside = Inside::Unit;
                        reading.unit = Some(Unit {
                            start,
                            end,
                            end_known: end > start,
                            ..Unit::default()
                        });
                    }
                }
                if closed {
                    if inside == Inside::Unit
                        && let Some(reading) = &mut now
                    {
                        reading.unit = None;
                    }
                    if inside == Inside::Line {
                        now = None;
                    }
                    if inside == Inside::Listed {
                        listed = None;
                    }
                    continue;
                }
                if stack.len() >= DEEPEST {
                    return None;
                }
                stack.push(inside);
            }
            Token::Text(text) => {
                if let Some(read) = &mut listed {
                    let room = LONGEST_LATIN.saturating_sub(read.1.len());
                    read.1.extend(text.chars().take(room));
                } else if let Some(reading) = &mut now {
                    if latin && !back && reading.latin.len() < LONGEST_LATIN {
                        reading.latin.push_str(&text);
                    } else if !unread {
                        reading.text(&text, back);
                    }
                }
            }
            Token::Close => match stack.pop()? {
                Inside::Unit => {
                    now.as_mut()?.unit_ends(back)?;
                }
                Inside::Line => {
                    let line = now.take()?.done(&latins, spaced);
                    timed |= line.units.len() > 1;
                    if lines.len() >= MOST_LINES {
                        return None;
                    }
                    lines.push(line);
                }
                Inside::Listed => {
                    if let Some((key, text)) = listed.take()
                        && latins.len() < MOST_LINES
                    {
                        let mut after = text.split(ENDS).skip(1);
                        spaced |= after.any(|part| part.starts_with(char::is_whitespace));
                        latins.insert(key, text);
                    }
                }
                Inside::Other | Inside::Back | Inside::Latin | Inside::Unread => {
                    if let Some(read) = &mut listed {
                        read.1.push(ENDS);
                    }
                }
            },
        }
    }
    Lyrics {
        timing: if timed { Timing::Units } else { Timing::Lines },
        lines,
    }
    .settled()
    .filter(|lyrics| lyrics.lines.iter().any(|line| line.end > 0))
}
