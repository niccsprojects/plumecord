use std::collections::BTreeMap;

use phoenix_themes::ThemeMode;

const GLOBAL: [&str; 11] = [
    ":root",
    "html",
    "body",
    "*",
    "#app-mount",
    ".visual-refresh",
    ".app-focused",
    ".theme-dark",
    ".theme-light",
    ".theme-darker",
    ".theme-midnight",
];
const DROPPED: [&str; 3] = [":not(", ":is(", ":where("];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    Style(String, Option<String>),
    Not(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
}

impl Cond {
    #[must_use]
    pub fn holds(&self, vars: &BTreeMap<String, String>) -> bool {
        match self {
            Self::Style(name, None) => vars.get(name).is_some_and(|value| !value.trim().is_empty()),
            Self::Style(name, Some(want)) => vars
                .get(name)
                .is_some_and(|value| words(value) == words(want)),
            Self::Not(inner) => !inner.holds(vars),
            Self::All(all) => all.iter().all(|cond| cond.holds(vars)),
            Self::Any(any) => any.iter().any(|cond| cond.holds(vars)),
        }
    }
}

fn words(text: &str) -> Vec<&str> {
    text.split_ascii_whitespace().collect()
}

const LIGHT: u8 = 1;
const DARK: u8 = 2;
const DARKER: u8 = 4;
const MIDNIGHT: u8 = 8;
const DARKS: u8 = DARK | DARKER | MIDNIGHT;

const SURFACES: [(&str, &str, &[&str]); 6] = [
    ("guilds", "background-tertiary", &["background-base-lowest"]),
    (
        "privateChannels",
        "background-secondary",
        &["background-base-lower"],
    ),
    (
        "sidebarList",
        "background-secondary",
        &["background-base-lower"],
    ),
    ("panels", "background-secondary-alt", &[]),
    (
        "chatContent",
        "background-primary",
        &["background-base-low", "chat-background-default"],
    ),
    ("channelTextArea", "channeltextarea-background", &[]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Dark,
    Darker,
    Midnight,
}

impl Flavor {
    const fn bit(self) -> u8 {
        match self {
            Self::Dark => DARK,
            Self::Darker => DARKER,
            Self::Midnight => MIDNIGHT,
        }
    }

    #[must_use]
    pub fn of(scopes: &[Scope]) -> Self {
        let named = |flavor: Self| scopes.iter().any(|scope| scope.names(flavor));
        [Self::Dark, Self::Midnight, Self::Darker]
            .into_iter()
            .find(|&flavor| named(flavor))
            .unwrap_or(Self::Dark)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope(u8);

impl Scope {
    pub const ALL: Self = Self(LIGHT | DARKS);

    #[must_use]
    pub const fn in_mode(self, mode: ThemeMode) -> Option<Self> {
        let bits = self.0
            & match mode {
                ThemeMode::Dark => DARKS,
                ThemeMode::Light => LIGHT,
            };
        if bits == 0 { None } else { Some(Self(bits)) }
    }

    #[must_use]
    pub const fn both_modes(self) -> bool {
        self.0 & LIGHT != 0 && self.0 & DARKS != 0
    }

    #[must_use]
    pub const fn applies(self, mode: ThemeMode, flavor: Flavor) -> bool {
        self.0
            & match mode {
                ThemeMode::Dark => flavor.bit(),
                ThemeMode::Light => LIGHT,
            }
            != 0
    }

    const fn names(self, flavor: Flavor) -> bool {
        self.0 & LIGHT == 0 && self.0 & flavor.bit() != 0
    }
}

#[must_use]
pub fn global_mode(selectors: &str) -> Option<Scope> {
    let read = split_top(selectors, b',')
        .into_iter()
        .map(selector_mode)
        .collect::<Option<Vec<_>>>()?;
    let plain: Vec<Option<u8>> = read
        .iter()
        .filter(|(_, classes)| *classes <= 1)
        .map(|(class, _)| *class)
        .collect();
    let classes = if plain.is_empty() {
        read.iter().map(|(class, _)| *class).collect()
    } else {
        plain
    };
    let bits = classes
        .iter()
        .fold(0, |bits, class| bits | class.unwrap_or(Scope::ALL.0));
    (bits != 0).then_some(Scope(bits))
}

#[must_use]
pub fn surface_family(alias: &str) -> &'static [&'static str] {
    SURFACES
        .iter()
        .find(|(_, name, _)| *name == alias)
        .map_or(&[], |(_, _, family)| family)
}

#[must_use]
pub fn surface(selector: &str) -> Option<(&'static str, Scope)> {
    let selector = selector.trim();
    let start = selector
        .rfind(|c: char| c.is_ascii_whitespace() || c == '>')
        .map_or(0, |at| at + 1);
    let (ancestors, subject) = selector.split_at(start);
    let class = subject.strip_prefix('.')?;
    let (base, hash) = class.split_once(['_', '-'])?;
    let hashed = !hash.is_empty()
        && class
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    let &(_, alias, _) = SURFACES
        .iter()
        .find(|(name, _, _)| hashed && *name == base)?;
    let ancestors = ancestors
        .trim_end_matches(|c: char| c.is_ascii_whitespace() || c == '>')
        .trim();
    let scope = if ancestors.is_empty() {
        Scope::ALL
    } else {
        global_mode(ancestors)?
    };
    Some((alias, scope))
}

fn selector_mode(selector: &str) -> Option<(Option<u8>, usize)> {
    let kept = without_dropped(&selector.to_ascii_lowercase());
    let mut class = None;
    let mut classes = 0;
    let mut any = false;
    for compound in kept.split(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '+' | '~')) {
        for token in simple_tokens(compound) {
            if !GLOBAL.contains(&token) {
                return None;
            }
            any = true;
            let found = match token {
                ".theme-light" => Some(LIGHT),
                ".theme-dark" => Some(DARK),
                ".theme-darker" => Some(DARKER),
                ".theme-midnight" => Some(MIDNIGHT),
                _ => None,
            };
            if found.is_some() {
                class = found;
                classes += 1;
            }
        }
    }
    any.then_some((class, classes))
}

fn simple_tokens(compound: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    for (at, byte) in compound.bytes().enumerate().skip(1) {
        if matches!(byte, b'.' | b'#' | b':' | b'[') {
            tokens.push(&compound[start..at]);
            start = at;
        }
    }
    if start < compound.len() {
        tokens.push(&compound[start..]);
    }
    tokens
}

fn without_dropped(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let mut kept = 0;
    let mut at = 0;
    while let Some(found) = selector[at..].find(':') {
        let colon = at + found;
        let rest = &selector[colon..];
        match DROPPED.iter().find(|name| rest.starts_with(*name)) {
            Some(name) => {
                out.push_str(&selector[kept..colon]);
                let Some(close) = closing(selector, colon + name.len()) else {
                    return out;
                };
                kept = close + 1;
                at = kept;
            }
            None => at = colon + 1,
        }
    }
    out.push_str(&selector[kept..]);
    out
}

const fn closing(text: &str, from: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut quote = None;
    let bytes = text.as_bytes();
    let mut at = from;
    while at < bytes.len() {
        let byte = bytes[at];
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) if byte == b'\\' => at += 1,
            Some(_) => {}
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'\\' => at += 1,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            },
        }
        at += 1;
    }
    None
}

#[must_use]
pub fn split_top(text: &str, separator: u8) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) if byte == b'\\' => at += 1,
            Some(_) => {}
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'\\' => at += 1,
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                _ if byte == separator && depth == 0 => {
                    parts.push(&text[start..at]);
                    start = at + 1;
                }
                _ => {}
            },
        }
        at += 1;
    }
    parts.push(&text[start.min(text.len())..]);
    parts
}

#[must_use]
pub fn media_mode(head: &str) -> Option<ThemeMode> {
    let query: String = head
        .get(6..)?
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    match query.as_str() {
        "(prefers-color-scheme:dark)" => Some(ThemeMode::Dark),
        "(prefers-color-scheme:light)" => Some(ThemeMode::Light),
        _ => None,
    }
}

#[must_use]
pub fn container(head: &str) -> Option<Cond> {
    let mut text = head.get(10..)?.trim();
    let first = text
        .split(|c: char| c.is_ascii_whitespace() || c == '(')
        .next()
        .unwrap_or_default();
    if !first.is_empty()
        && !first.eq_ignore_ascii_case("not")
        && !first.eq_ignore_ascii_case("style")
    {
        text = text[first.len()..].trim_start();
    }
    condition(text, 0)
}

const MAX_DEPTH: usize = 16;

fn condition(text: &str, depth: usize) -> Option<Cond> {
    if depth > MAX_DEPTH {
        return None;
    }
    let text = text.trim();
    if let Some(rest) = keyword(text, "not") {
        let (term, after) = term(rest, depth)?;
        return after.trim().is_empty().then(|| Cond::Not(Box::new(term)));
    }
    let (first, mut rest) = term(text, depth)?;
    let mut terms = vec![first];
    let mut joiner: Option<&str> = None;
    loop {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            break;
        }
        let (word, after) = ["and", "or"]
            .into_iter()
            .find_map(|word| keyword(trimmed, word).map(|after| (word, after)))?;
        if joiner.is_some_and(|joined| joined != word) {
            return None;
        }
        joiner = Some(word);
        let (next, after) = term(after, depth)?;
        terms.push(next);
        rest = after;
    }
    Some(match (joiner, terms.len()) {
        (_, 1) => terms.pop()?,
        (Some("or"), _) => Cond::Any(terms),
        _ => Cond::All(terms),
    })
}

fn keyword<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let head = text.get(..word.len())?;
    let rest = &text[word.len()..];
    (head.eq_ignore_ascii_case(word)
        && rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '('))
    .then_some(rest)
}

fn term(text: &str, depth: usize) -> Option<(Cond, &str)> {
    let text = text.trim_start();
    let open = if text
        .get(..6)
        .is_some_and(|head| head.eq_ignore_ascii_case("style("))
    {
        6
    } else if text.starts_with('(') {
        1
    } else {
        return None;
    };
    let close = closing(text, open)?;
    let inside = text[open..close].trim();
    let cond = if inside.starts_with("--") {
        style(inside)?
    } else {
        condition(inside, depth + 1)?
    };
    Some((cond, &text[close + 1..]))
}

fn style(inside: &str) -> Option<Cond> {
    let (name, value) = match inside.split_once(':') {
        Some((name, value)) => (name.trim(), Some(value.trim())),
        None => (inside, None),
    };
    let valid = name.len() > 2
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') || byte >= 0x80
        });
    valid.then(|| Cond::Style(name.to_ascii_lowercase(), value.map(str::to_owned)))
}
