#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mention {
    User(u64),
    Channel(u64),
    Role(u64),
}

pub trait Names {
    fn user(&self, id: u64) -> Option<&str>;
    fn channel(&self, id: u64) -> Option<&str>;
    fn role(&self, id: u64) -> Option<&str>;
    fn time(&self, seconds: i64, style: u8) -> String;

    fn emoji(&self, name: &str, _id: u64, _animated: bool) -> String {
        format!(":{name}:")
    }
}

pub fn mentions(text: &str) -> Vec<Mention> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices('<') {
        if let Some((_, Token::Mention(mention))) = token(&text[at..]) {
            found.push(mention);
        }
    }
    found
}

pub fn plain(text: &str, names: &impl Names, now: u64) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let Some((start, body, end)) = code_block(rest) else {
            prose(rest, names, now, &mut out);
            break;
        };
        prose(&rest[..start], names, now, &mut out);
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(body);
        rest = &rest[end..];
        if !rest.is_empty() && !rest.starts_with('\n') {
            out.push('\n');
        }
    }
    out
}

const PICTURE: char = '\u{F8F0}';
const PICTURE_END: char = '\u{F8F1}';

struct Pictured<'a, N>(&'a N);

impl<N: Names> Names for Pictured<'_, N> {
    fn user(&self, id: u64) -> Option<&str> {
        self.0.user(id)
    }

    fn channel(&self, id: u64) -> Option<&str> {
        self.0.channel(id)
    }

    fn role(&self, id: u64) -> Option<&str> {
        self.0.role(id)
    }

    fn time(&self, seconds: i64, style: u8) -> String {
        self.0.time(seconds, style)
    }

    fn emoji(&self, name: &str, id: u64, animated: bool) -> String {
        let kind = if animated { "a:" } else { ":" };
        format!("{PICTURE}{kind}{name}:{id}{PICTURE_END}")
    }
}

pub fn pictured(text: &str, names: &impl Names, now: u64) -> String {
    let own = text.replace([PICTURE, PICTURE_END], "");
    plain(&own, &Pictured(names), now)
}

pub fn pictured_part(text: &str, names: &impl Names, now: u64) -> String {
    let own = text.replace([PICTURE, PICTURE_END], "");
    let mut out = String::with_capacity(own.len());
    inline(&own, &Pictured(names), now, DEEPEST, &mut out);
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Emoji { id: u64, animated: bool },
}

pub fn pieces(line: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    for (at, part) in line.split(PICTURE).enumerate() {
        let (picture, text) = part
            .split_once(PICTURE_END)
            .filter(|_| at > 0)
            .map_or((None, part), |(picture, text)| (Some(picture), text));
        if let Some(picture) = picture
            && let Some((name, id)) = picture.rsplit_once(':')
            && let Some(id) = snowflake(id)
        {
            found.push(Piece::Emoji {
                id,
                animated: name.starts_with('a'),
            });
        }
        found.extend(text.split_inclusive(' ').map(Piece::Text));
    }
    found
}

pub fn unpictured(text: &str) -> String {
    let mut parts = text.split(PICTURE);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (picture, rest) = part.split_once(PICTURE_END).unwrap_or(("", part));
        if let Some(name) = picture.split(':').nth(1) {
            out.push(':');
            out.push_str(name);
            out.push(':');
        }
        out.push_str(rest);
    }
    out
}

fn code_block(text: &str) -> Option<(usize, &str, usize)> {
    let start = text.find("```")?;
    let inner = start + 3;
    let len = text[inner..].find("```")?;
    let mut body = &text[inner..inner + len];
    if let Some((first, code)) = body.split_once('\n')
        && !first.is_empty()
        && first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_+-.#".contains(&b))
    {
        body = code;
    }
    Some((start, body.trim_matches('\n'), inner + len + 3))
}

fn prose(text: &str, names: &impl Names, now: u64, out: &mut String) {
    let lines = text
        .split('\n')
        .map(|line| {
            let line = line
                .strip_prefix(">>> ")
                .or_else(|| line.strip_prefix("> "))
                .unwrap_or(line);
            for heading in ["### ", "## ", "# ", "-# "] {
                if let Some(rest) = line.strip_prefix(heading) {
                    return rest.to_owned();
                }
            }
            let indent = line.len() - line.trim_start_matches(' ').len();
            let item = &line[indent..];
            item.strip_prefix("- ")
                .or_else(|| item.strip_prefix("* "))
                .map_or_else(
                    || line.to_owned(),
                    |rest| format!("{}• {rest}", &line[..indent]),
                )
        })
        .collect::<Vec<_>>()
        .join("\n");
    inline(&lines, names, now, DEEPEST, out);
}

const DEEPEST: u8 = 16;
const MARKS: [&str; 6] = ["**", "__", "~~", "||", "*", "_"];

fn inline(text: &str, names: &impl Names, now: u64, deeper: u8, out: &mut String) {
    let Some(deeper) = deeper.checked_sub(1) else {
        out.push_str(text);
        return;
    };
    let mut unclosed = [usize::MAX; MARKS.len()];
    let mut at = 0;
    'scan: while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        match c {
            '\\' => {
                if let Some(next) = rest[1..].chars().next()
                    && next.is_ascii_punctuation()
                {
                    out.push(next);
                    at += 1 + next.len_utf8();
                    continue;
                }
            }
            '`' => {
                let ticks = if rest.starts_with("``") { 2 } else { 1 };
                if let Some(len) = rest[ticks..].find(&rest[..ticks])
                    && len > 0
                {
                    out.push_str(rest[ticks..ticks + len].trim());
                    at += ticks + len + ticks;
                    continue;
                }
            }
            '<' => {
                if let Some((len, token)) = token(rest) {
                    token.write(names, now, out);
                    at += len;
                    continue;
                }
            }
            '[' => {
                if let Some((label, len)) = masked_link(rest) {
                    inline(label, names, now, deeper, out);
                    at += len;
                    continue;
                }
            }
            _ => {}
        }
        for (n, mark) in MARKS.into_iter().enumerate() {
            if !rest.starts_with(mark) || !opens(text, at, mark) || at > unclosed[n] {
                continue;
            }
            match closing(text, at, mark) {
                Some(len) => {
                    inline(
                        &text[at + mark.len()..at + mark.len() + len],
                        names,
                        now,
                        deeper,
                        out,
                    );
                    at += len + 2 * mark.len();
                    continue 'scan;
                }
                None => unclosed[n] = unclosed[n].min(at),
            }
        }
        out.push(c);
        at += c.len_utf8();
    }
}

const STYLES: [&str; 7] = ["`", "\\", "**", "__", "~~", "||", "]("];
const LINE_STARTS: [&str; 8] = ["# ", "## ", "### ", "-# ", "- ", "* ", "> ", ">>> "];

pub fn styled(text: &str) -> bool {
    STYLES.iter().any(|style| text.contains(style))
        || text.lines().any(|line| {
            let line = line.trim_start();
            let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
            LINE_STARTS.iter().any(|start| line.starts_with(start))
                || number.len() < line.len() && number.starts_with(". ")
        })
        || ["*", "_"].into_iter().any(|mark| {
            text.match_indices(mark)
                .find(|&(at, _)| opens(text, at, mark))
                .is_some_and(|(at, _)| closing(text, at, mark).is_some())
        })
}

pub fn token_len(text: &str) -> Option<usize> {
    text.starts_with('<')
        .then(|| token(text))?
        .map(|(len, _)| len)
}

const fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn opens(text: &str, at: usize, mark: &str) -> bool {
    let bytes = text.as_bytes();
    let next = bytes.get(at + mark.len());
    match mark {
        "*" => next.is_some_and(|b| *b != b'*' && !b.is_ascii_whitespace()),
        "_" => next != Some(&b'_') && (at == 0 || !word(bytes[at - 1])),
        _ => true,
    }
}

fn closing(text: &str, at: usize, mark: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let start = at + mark.len();
    let single = mark.len() == 1;
    let lead = mark.as_bytes()[0];
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if single && bytes[i] == lead && bytes.get(i + 1) == Some(&lead) {
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(mark.as_bytes()) && i > start {
            let after = bytes.get(i + mark.len()).copied();
            let ok = match mark {
                "*" => !bytes[i - 1].is_ascii_whitespace(),
                "_" => after.is_none_or(|b| !word(b)),
                _ => after != Some(lead),
            };
            if ok {
                return Some(i - start);
            }
        }
        i += 1;
    }
    None
}

fn masked_link(text: &str) -> Option<(&str, usize)> {
    let close = text.find("](")?;
    let label = &text[1..close];
    if label.is_empty() || label.contains(['\n', '[']) {
        return None;
    }
    let url = &text[close + 2..];
    let end = url.find(')')?;
    let target = url[..end].trim_matches(|c| c == '<' || c == '>');
    if !(target.starts_with("https://") || target.starts_with("http://"))
        || target.contains(char::is_whitespace)
    {
        return None;
    }
    Some((label, close + 2 + end + 1))
}

enum Token<'a> {
    Mention(Mention),
    Emoji {
        name: &'a str,
        id: u64,
        animated: bool,
    },
    Time(i64, u8),
    Command(&'a str),
    Text(&'static str),
    Link(&'a str),
}

impl Token<'_> {
    fn write(&self, names: &impl Names, now: u64, out: &mut String) {
        match *self {
            Self::Mention(Mention::User(id)) => {
                out.push('@');
                out.push_str(names.user(id).unwrap_or("unknown-user"));
            }
            Self::Mention(Mention::Role(id)) => {
                let name = names.role(id).unwrap_or("deleted-role");
                if !name.starts_with('@') {
                    out.push('@');
                }
                out.push_str(name);
            }
            Self::Mention(Mention::Channel(id)) => {
                out.push('#');
                out.push_str(names.channel(id).unwrap_or("unknown"));
            }
            Self::Emoji { name, id, animated } => out.push_str(&names.emoji(name, id, animated)),
            Self::Time(secs, style) => out.push_str(&timestamp(secs, style, names, now)),
            Self::Command(name) => {
                out.push('/');
                out.push_str(name);
            }
            Self::Text(text) => out.push_str(text),
            Self::Link(url) => out.push_str(url),
        }
    }
}

fn snowflake(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn token(text: &str) -> Option<(usize, Token<'_>)> {
    let end = text.find('>')?;
    let inner = &text[1..end];
    let len = end + 1;
    if let Some(link) = inner
        .strip_prefix("https://")
        .or_else(|| inner.strip_prefix("http://"))
        && !link.is_empty()
        && !inner.contains(char::is_whitespace)
    {
        return Some((len, Token::Link(inner)));
    }
    let token = if let Some(id) = inner.strip_prefix("@&") {
        Token::Mention(Mention::Role(snowflake(id)?))
    } else if let Some(id) = inner.strip_prefix('@') {
        Token::Mention(Mention::User(snowflake(
            id.strip_prefix('!').unwrap_or(id),
        )?))
    } else if let Some(id) = inner.strip_prefix('#') {
        Token::Mention(Mention::Channel(snowflake(id)?))
    } else if let Some(emoji) = inner.strip_prefix("a:").or_else(|| inner.strip_prefix(':')) {
        let (name, id) = emoji.split_once(':')?;
        if name.is_empty() || !name.bytes().all(word) {
            return None;
        }
        Token::Emoji {
            name,
            id: snowflake(id)?,
            animated: inner.starts_with('a'),
        }
    } else if let Some(time) = inner.strip_prefix("t:") {
        let (secs, style) = match time.split_once(':') {
            Some((secs, style))
                if style.len() == 1 && b"tTdDfFsSR".contains(&style.as_bytes()[0]) =>
            {
                (secs, style.as_bytes()[0])
            }
            Some(_) => return None,
            None => (time, b'f'),
        };
        Token::Time(secs.parse().ok()?, style)
    } else if let Some(command) = inner.strip_prefix('/') {
        let (name, id) = command.rsplit_once(':')?;
        snowflake(id)?;
        if name.is_empty() {
            return None;
        }
        Token::Command(name)
    } else {
        Token::Text(match inner.strip_prefix("id:")? {
            "customize" => "Channels & Roles",
            "browse" => "Browse Channels",
            "guide" => "Server Guide",
            "linked-roles" => "Linked Roles",
            _ => return None,
        })
    };
    Some((len, token))
}

fn timestamp(secs: i64, style: u8, names: &impl Names, now: u64) -> String {
    if style == b'R' {
        return relative(secs, now);
    }
    names.time(secs, style)
}

fn relative(secs: i64, now: u64) -> String {
    let now = i64::try_from(now / 1000).unwrap_or(i64::MAX);
    let delta = secs.saturating_sub(now);
    let span = delta.unsigned_abs();
    let (count, unit) = match span {
        0..60 => (span, "second"),
        60..3600 => (span / 60, "minute"),
        3600..86_400 => (span / 3600, "hour"),
        86_400..2_592_000 => (span / 86_400, "day"),
        2_592_000..31_536_000 => (span / 2_592_000, "month"),
        _ => (span / 31_536_000, "year"),
    };
    let plural = if count == 1 { "" } else { "s" };
    if delta >= 0 {
        format!("in {count} {unit}{plural}")
    } else {
        format!("{count} {unit}{plural} ago")
    }
}
