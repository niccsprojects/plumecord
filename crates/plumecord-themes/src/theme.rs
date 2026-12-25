use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};
use std::ops::{Range, RangeInclusive};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use phoenix_themes::Color;
use toml::{Table, Value};

use crate::derive::Tones;
use crate::is_token;
use crate::slots::{COLORS, CORNERS, HIDEABLE, color_tables, is_color_slot};
use crate::store::{MAX_IMAGE, is_sha};
use crate::text::{capped, plain};

pub const FORMAT: u32 = 1;
pub const MAX_TEXT: usize = 256 * 1024;
pub const MAX_FILE: usize = MAX_TEXT + MAX_DATA;
pub const MAX_DEPTH: usize = 8;
pub const MAX_TOKENS: usize = 1024;
pub const MAX_HIDE: usize = 32;
const MAX_DATA: usize = MAX_IMAGE.div_ceil(3) * 4;
const MAX_UNKNOWN: usize = 64;
const MAX_NAME: usize = 64;
const MAX_AUTHOR: usize = 64;
const MAX_DESCRIPTION: usize = 280;
pub const SURFACES: f32 = 0.6;
pub const ZOOM: (f32, f32) = (0.5, 4.0);
const UNTITLED: &str = "Untitled theme";
const HEADER: &str = "# Plumecord theme, format 1";
const SECTIONS: [&str; 7] = [
    "tokens",
    "shape",
    "type",
    "density",
    "wallpaper",
    "effects",
    "layout",
];

type Split = (Range<usize>, Range<usize>);

pub(crate) trait Word: Copy + PartialEq + 'static {
    const WORDS: &'static [(&'static str, Self)];

    fn word(self) -> &'static str {
        Self::WORDS
            .iter()
            .find(|(_, value)| *value == self)
            .map_or("", |(word, _)| word)
    }
}

macro_rules! words {
    ($name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl Word for $name {
            const WORDS: &'static [(&'static str, Self)] = &[$(($word, Self::$variant)),+];
        }
    };
}

words!(Base { Dark = "dark", Darker = "darker", Midnight = "midnight", Light = "light" });
words!(Fit {
    Cover = "cover",
    Contain = "contain",
    Tile = "tile",
    Center = "center",
    Custom = "custom",
});
words!(Area { Chat = "chat", Window = "window" });
words!(Spacing { Tight = "tight", Normal = "normal", Roomy = "roomy" });
words!(Panels { Attached = "attached", Floating = "floating" });
words!(Side { Left = "left", Right = "right" });
words!(MemberList { Right = "right", Left = "left", Hidden = "hidden" });
words!(Messages { Cozy = "cozy", Compact = "compact" });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gradient {
    pub from: Color,
    pub to: Color,
    pub angle: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wallpaper {
    pub image: Option<String>,
    pub video: bool,
    pub data: Option<Vec<u8>>,
    pub area: Area,
    pub fit: Fit,
    pub dim: f32,
    pub blur: u8,
    pub surfaces: f32,
    pub animate: bool,
    pub zoom: f32,
    pub focus: (f32, f32),
    pub tones: Option<Tones>,
}

impl Wallpaper {
    #[must_use]
    pub const fn plays(&self) -> bool {
        self.video && self.animate && self.image.is_some()
    }
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self {
            image: None,
            video: false,
            data: None,
            area: Area::Window,
            fit: Fit::Cover,
            dim: 0.0,
            blur: 0,
            surfaces: SURFACES,
            animate: true,
            zoom: 1.0,
            focus: (0.5, 0.5),
            tones: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub panels: Option<Panels>,
    pub gap: Option<u8>,
    pub server_list: Option<Side>,
    pub member_list: Option<MemberList>,
    pub channel_list_width: Option<u16>,
    pub member_list_width: Option<u16>,
    pub chat_max_width: Option<u16>,
    pub messages: Option<Messages>,
    pub hide: Vec<&'static str>,
    pub header_height: Option<u8>,
    pub floating_composer: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    pub name: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub base: Option<Base>,
    pub colors: BTreeMap<String, Color>,
    pub tokens: BTreeMap<String, Color>,
    pub radius: Option<f32>,
    pub corners: BTreeMap<String, u8>,
    pub font: Option<String>,
    pub code_font: Option<String>,
    pub size: Option<u8>,
    pub density_messages: Option<Spacing>,
    pub density_lists: Option<Spacing>,
    pub wallpaper: Option<Wallpaper>,
    pub accent_gradient: Option<Gradient>,
    pub background_gradient: Option<Gradient>,
    pub layout: Layout,
    pub skipped: Vec<String>,
    pub unknown: Vec<String>,
    pub kept: Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    #[error("The theme file is too large")]
    TooLarge,
    #[error("This is not a theme file")]
    NotText,
    #[error("Vencord and BetterDiscord themes don't work here. Pick or make a Plumecord theme")]
    Vencord,
    #[error("This is not a Plumecord theme file")]
    NotATheme,
    #[error("This theme needs a newer Plumecord. Update Plumecord to use it")]
    Newer(u32),
    #[error("The theme file is damaged near line {line}")]
    Damaged { line: usize },
    #[error("The theme file is nested too deeply")]
    TooDeep,
}

pub fn parse(bytes: &[u8]) -> Result<Theme, FormatError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let found = sized(bytes)?;
    let (rest, data) = match &found {
        Some((line, value)) => {
            let mut rest = Vec::with_capacity(bytes.len() - line.len());
            rest.extend_from_slice(&bytes[..line.start]);
            rest.extend_from_slice(&bytes[line.end..]);
            (Cow::Owned(rest), Some(&bytes[value.clone()]))
        }
        None => (Cow::Borrowed(bytes), None),
    };
    let text = std::str::from_utf8(&rest).map_err(|_| FormatError::NotText)?;
    if vencord(text) {
        return Err(FormatError::Vencord);
    }
    if too_deep(text.as_bytes()) {
        return Err(FormatError::TooDeep);
    }
    let mut root = text
        .parse::<Table>()
        .map_err(|error| FormatError::Damaged {
            line: line_of(text, error.span().map_or(0, |span| span.start)),
        })?;
    let format = match root.get("plumecord-theme") {
        Some(Value::Integer(format)) if *format >= 1 => *format,
        _ => return Err(FormatError::NotATheme),
    };
    if format > i64::from(FORMAT) {
        return Err(FormatError::Newer(
            u32::try_from(format).unwrap_or(u32::MAX),
        ));
    }
    if let (Some((line, _)), Some(data)) = (&found, data) {
        let damaged = FormatError::Damaged {
            line: line_of(text, line.start),
        };
        let Some(Value::Table(wallpaper)) = root.get_mut("wallpaper") else {
            return Err(damaged);
        };
        if wallpaper.contains_key("data") {
            return Err(damaged);
        }
        let data = std::str::from_utf8(data).map_err(|_| FormatError::NotText)?;
        wallpaper.insert("data".to_owned(), Value::String(data.to_owned()));
    }
    Ok(read(&root))
}

pub(crate) fn fits(bytes: &[u8]) -> bool {
    sized(bytes).is_ok()
}

fn sized(bytes: &[u8]) -> Result<Option<Split>, FormatError> {
    if bytes.len() > MAX_FILE {
        return Err(FormatError::TooLarge);
    }
    let found = data_line(bytes);
    let data = found.as_ref().map_or(0, |(_, value)| value.len());
    if bytes.len() - data > MAX_TEXT || data > MAX_DATA {
        return Err(FormatError::TooLarge);
    }
    Ok(found)
}

#[must_use]
pub fn write(theme: &Theme) -> String {
    write_shared(theme, None)
}

#[must_use]
pub fn merge(theme: &Theme, look: &Theme) -> Theme {
    let mut out = theme.clone();
    out.base = look.base.or(theme.base);
    out.colors.extend(look.colors.clone());
    out.tokens.extend(look.tokens.clone());
    out.corners.extend(look.corners.clone());
    out.radius = look.radius.or(theme.radius);
    out.font = look.font.clone().or_else(|| theme.font.clone());
    out.code_font = look.code_font.clone().or_else(|| theme.code_font.clone());
    out.size = look.size.or(theme.size);
    out.density_messages = look.density_messages.or(theme.density_messages);
    out.density_lists = look.density_lists.or(theme.density_lists);
    out.wallpaper = look.wallpaper.clone().or_else(|| theme.wallpaper.clone());
    out.accent_gradient = look.accent_gradient.or(theme.accent_gradient);
    out.background_gradient = look.background_gradient.or(theme.background_gradient);
    let (base, top) = (&theme.layout, &look.layout);
    out.layout = Layout {
        panels: top.panels.or(base.panels),
        gap: top.gap.or(base.gap),
        server_list: top.server_list.or(base.server_list),
        member_list: top.member_list.or(base.member_list),
        channel_list_width: top.channel_list_width.or(base.channel_list_width),
        member_list_width: top.member_list_width.or(base.member_list_width),
        chat_max_width: top.chat_max_width.or(base.chat_max_width),
        messages: top.messages.or(base.messages),
        hide: HIDEABLE
            .iter()
            .copied()
            .filter(|name| base.hide.contains(name) || top.hide.contains(name))
            .collect(),
        header_height: top.header_height.or(base.header_height),
        floating_composer: top.floating_composer.or(base.floating_composer),
    };
    out.skipped.extend(look.skipped.iter().cloned());
    for path in &look.unknown {
        if out.unknown.len() < MAX_UNKNOWN && !out.unknown.contains(path) {
            out.unknown.push(path.clone());
        }
    }
    overlay(&mut out.kept, &look.kept);
    out
}

fn overlay(base: &mut Table, top: &Table) {
    for (key, value) in top {
        match (base.get_mut(key), value) {
            (Some(Value::Table(under)), Value::Table(over)) => overlay(under, over),
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

fn data_line(bytes: &[u8]) -> Option<Split> {
    let mut found = None;
    let mut wallpaper = false;
    let mut depth = 0_usize;
    let mut start = true;
    let mut at = 0;
    while at < bytes.len() {
        if start && depth == 0 {
            start = false;
            let line = at;
            while matches!(bytes.get(at), Some(b' ' | b'\t')) {
                at += 1;
            }
            if bytes.get(at) == Some(&b'[') {
                let (_, end) = header_depth(bytes, at);
                wallpaper = &bytes[at..end] == b"[wallpaper]";
                at = end;
            } else if wallpaper && let Some((value, end)) = data_value(bytes, at) {
                if found.is_some() {
                    return None;
                }
                found = Some((line..end, value));
                at = end;
            }
            continue;
        }
        match bytes[at] {
            b'"' | b'\'' => {
                at = past_string(bytes, at);
                continue;
            }
            b'#' => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth = depth.saturating_sub(1),
            b'\n' => start = true,
            _ => {}
        }
        at += 1;
    }
    found
}

fn data_value(bytes: &[u8], at: usize) -> Option<(Range<usize>, usize)> {
    let blank = |at: &mut usize, also: &[u8]| {
        while bytes
            .get(*at)
            .is_some_and(|b| matches!(b, b' ' | b'\t') || also.contains(b))
        {
            *at += 1;
        }
    };
    let mut at = at;
    if !bytes[at..].starts_with(b"data") {
        return None;
    }
    at += 4;
    blank(&mut at, &[]);
    (bytes.get(at) == Some(&b'=')).then_some(())?;
    at += 1;
    blank(&mut at, &[]);
    (bytes.get(at) == Some(&b'"')).then_some(())?;
    at += 1;
    let value = at;
    while bytes
        .get(at)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        at += 1;
    }
    let value = value..at;
    (bytes.get(at) == Some(&b'"')).then_some(())?;
    at += 1;
    blank(&mut at, b"\r");
    matches!(bytes.get(at), None | Some(b'\n')).then_some((value, at))
}

fn vencord(text: &str) -> bool {
    if text
        .lines()
        .any(|line| line.trim_start().starts_with("plumecord-theme"))
    {
        return false;
    }
    let lead = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap_or_default();
    ["/*", "@", ":root", ".theme-"]
        .iter()
        .any(|prefix| lead.starts_with(prefix))
        || text
            .lines()
            .any(|line| line.contains('{') && line.contains(':') && !line.contains('='))
}

fn too_deep(bytes: &[u8]) -> bool {
    let mut open: Vec<(bool, usize)> = Vec::new();
    let mut header = 0;
    let mut segments = 1;
    let mut key = true;
    let mut assigned = None;
    let mut at = 0;
    while at < bytes.len() {
        let level = open.last().map_or(header, |(_, level)| *level);
        match bytes[at] {
            b'"' | b'\'' => {
                at = past_string(bytes, at);
                continue;
            }
            b'#' => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            b'\n' if open.is_empty() => {
                key = true;
                segments = 1;
                assigned = None;
            }
            b'[' if key && open.is_empty() => {
                let (depth, end) = header_depth(bytes, at);
                if depth > MAX_DEPTH {
                    return true;
                }
                header = depth;
                at = end;
                continue;
            }
            b'.' if key => segments += 1,
            b'=' if key => {
                if level + segments > MAX_DEPTH {
                    return true;
                }
                assigned = Some(level + segments);
                key = false;
                segments = 1;
            }
            b @ (b'{' | b'[') if !key => {
                let inner = assigned.take().unwrap_or(level + 1);
                if inner > MAX_DEPTH {
                    return true;
                }
                open.push((b == b'{', inner));
                key = b == b'{';
                segments = 1;
            }
            b'}' | b']' => {
                open.pop();
                key = false;
                assigned = None;
            }
            b',' => {
                key = matches!(open.last(), Some((true, _)));
                segments = 1;
                assigned = None;
            }
            b if !key && !b.is_ascii_whitespace() => assigned = None,
            _ => {}
        }
        at += 1;
    }
    false
}

fn header_depth(bytes: &[u8], start: usize) -> (usize, usize) {
    let mut at = start + 1;
    let mut depth = 1;
    if bytes.get(at) == Some(&b'[') {
        at += 1;
    }
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' => {
                at = past_string(bytes, at);
                continue;
            }
            b'.' | b'[' => depth += 1,
            b']' | b'\n' => break,
            _ => {}
        }
        at += 1;
    }
    while bytes.get(at) == Some(&b']') {
        at += 1;
    }
    (depth, at)
}

fn past_string(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let escapes = quote == b'"';
    if bytes[start..].starts_with(&[quote; 3]) {
        let mut at = start + 3;
        while at < bytes.len() {
            if escapes && bytes[at] == b'\\' {
                at += 2;
            } else if bytes[at] == quote {
                let run = bytes[at..].iter().take_while(|&&b| b == quote).count();
                at += run;
                if run >= 3 {
                    return at;
                }
            } else {
                at += 1;
            }
        }
        return bytes.len();
    }
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if escapes => at += 2,
            b'\n' => return at,
            b if b == quote => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()
        .iter()
        .take(offset)
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

pub(crate) fn hex(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let packed = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        3 => {
            let nibble = |shift: u32| u8::try_from((packed >> shift & 0xf) * 17).ok();
            Some(Color::rgb(nibble(8)?, nibble(4)?, nibble(0)?))
        }
        6 => Some(Color::from_rgba_u32(packed << 8 | 0xff)),
        8 => Some(Color::from_rgba_u32(packed)),
        _ => None,
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || text.len() > MAX_IMAGE.div_ceil(3) * 4 {
        return None;
    }
    STANDARD
        .decode(text)
        .ok()
        .filter(|data| data.len() <= MAX_IMAGE)
}

fn real(value: &Value) -> Option<f64> {
    match value {
        Value::Float(number) => Some(*number),
        Value::Integer(number) => i32::try_from(*number).ok().map(f64::from),
        _ => None,
    }
}

#[expect(clippy::cast_possible_truncation)]
fn hundredths(value: f64) -> f32 {
    ((value * 100.0).round() / 100.0) as f32
}

#[derive(Default)]
struct Reader {
    skipped: Vec<String>,
    unknown: Vec<String>,
    kept: Table,
}

impl Reader {
    fn skip(&mut self, path: &[&str]) {
        self.skipped.push(capped(&path.join("."), MAX_NAME));
    }

    fn list(&mut self, path: &str) {
        if self.unknown.len() < MAX_UNKNOWN {
            self.unknown.push(capped(path, MAX_NAME));
        }
    }

    fn unknown(&mut self, path: &[&str], value: &Value) {
        self.list(&path.join("."));
        keep(&mut self.kept, path, value.clone());
    }

    fn check<T>(&mut self, path: &[&str], found: Option<T>) -> Option<T> {
        if found.is_none() {
            self.skip(path);
        }
        found
    }

    fn color(&mut self, path: &[&str], value: &Value) -> Option<Color> {
        self.check(path, value.as_str().and_then(hex))
    }

    fn int<T: TryFrom<i64>>(
        &mut self,
        path: &[&str],
        value: &Value,
        range: RangeInclusive<i64>,
    ) -> Option<T> {
        let found = value
            .as_integer()
            .filter(|number| range.contains(number))
            .and_then(|number| T::try_from(number).ok());
        self.check(path, found)
    }

    fn float(&mut self, path: &[&str], value: &Value, range: RangeInclusive<f64>) -> Option<f32> {
        let number = real(value).filter(|number| range.contains(number));
        self.check(path, number.map(hundredths))
    }

    fn fine(&mut self, path: &[&str], value: &Value) -> Option<f32> {
        let number = real(value).filter(|number| (0.0..=1.0).contains(number));
        self.check(
            path,
            number.map(|number| hundredths(number * 100.0) / 100.0),
        )
    }

    fn word<T: Word>(&mut self, path: &[&str], value: &Value) -> Option<T> {
        let found = value.as_str().and_then(|text| {
            T::WORDS
                .iter()
                .find(|(word, _)| *word == text)
                .map(|(_, found)| *found)
        });
        self.check(path, found)
    }

    fn text(&mut self, path: &[&str], value: &Value, max: usize) -> Option<String> {
        self.check(path, value.as_str().map(|text| capped(text, max)))
            .filter(|text| !text.is_empty())
    }

    fn family(&mut self, path: &[&str], value: &Value) -> Option<String> {
        self.check(path, value.as_str().and_then(plain))
    }

    fn entries<'v>(
        &mut self,
        path: &[&str],
        value: &'v Value,
        mut known: impl FnMut(&mut Self, &str, &[&str], &'v Value) -> bool,
    ) -> bool {
        let Some(table) = self.check(path, value.as_table()) else {
            return false;
        };
        for (key, value) in table {
            let full = [path, &[key.as_str()]].concat();
            if !known(self, key, &full, value) {
                self.unknown(&full, value);
            }
        }
        true
    }
}

fn keep(table: &mut Table, path: &[&str], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut table = table;
    for part in parents {
        let entry = table
            .entry((*part).to_owned())
            .or_insert_with(|| Value::Table(Table::new()));
        let Value::Table(inner) = entry else {
            return;
        };
        table = inner;
    }
    table.insert((*last).to_owned(), value);
}

fn read(root: &Table) -> Theme {
    let mut r = Reader::default();
    let mut theme = Theme {
        name: UNTITLED.to_owned(),
        ..Theme::default()
    };
    let tables: Vec<&str> = color_tables().collect();
    for (key, value) in root {
        let path = [key.as_str()];
        match key.as_str() {
            "plumecord-theme" => {}
            "name" => {
                if let Some(name) = r.text(&path, value, MAX_NAME) {
                    theme.name = name;
                }
            }
            "author" => theme.author = r.text(&path, value, MAX_AUTHOR),
            "description" => theme.description = r.text(&path, value, MAX_DESCRIPTION),
            "base" => theme.base = r.word(&path, value),
            "tokens" => {
                let mut seen = 0;
                r.entries(&path, value, |r, key, full, value| {
                    seen += 1;
                    if seen > MAX_TOKENS {
                        r.skip(full);
                    } else if !is_token(key) {
                        return false;
                    } else if let Some(color) = r.color(full, value) {
                        theme.tokens.insert(key.to_owned(), color);
                    }
                    true
                });
            }
            "shape" | "type" | "density" | "effects" | "layout" => {
                r.entries(&path, value, |r, inner, full, value| {
                    known(r, &mut theme, key, inner, full, value)
                });
            }
            "wallpaper" => theme.wallpaper = wallpaper(&mut r, &path, value),
            table if tables.contains(&table) => {
                r.entries(&path, value, |r, key, full, value| {
                    let slot = format!("{table}.{key}");
                    if !is_color_slot(&slot) {
                        return false;
                    }
                    if let Some(color) = r.color(full, value) {
                        theme.colors.insert(slot, color);
                    }
                    true
                });
            }
            _ => r.unknown(&path, value),
        }
    }
    theme.skipped = r.skipped;
    theme.unknown = r.unknown;
    theme.kept = r.kept;
    theme
}

fn known(
    r: &mut Reader,
    theme: &mut Theme,
    table: &str,
    key: &str,
    full: &[&str],
    value: &Value,
) -> bool {
    match (table, key) {
        ("shape", "radius") => theme.radius = r.float(full, value, 0.0..=2.5),
        ("shape", "corners") => {
            r.entries(full, value, |r, key, full, value| {
                if !CORNERS.contains(&key) {
                    return false;
                }
                if let Some(px) = r.int(full, value, 0..=32) {
                    theme.corners.insert(key.to_owned(), px);
                }
                true
            });
        }
        ("type", "font") => theme.font = r.family(full, value),
        ("type", "code-font") => theme.code_font = r.family(full, value),
        ("type", "size") => theme.size = r.int(full, value, 80..=130),
        ("density", "messages") => theme.density_messages = r.word(full, value),
        ("density", "lists") => theme.density_lists = r.word(full, value),
        ("effects", "accent-gradient") => theme.accent_gradient = gradient(r, full, value),
        ("effects", "background-gradient") => {
            theme.background_gradient = gradient(r, full, value);
        }
        ("layout", _) => return layout_key(r, &mut theme.layout, key, full, value),
        _ => return false,
    }
    true
}

fn wallpaper(r: &mut Reader, path: &[&str], value: &Value) -> Option<Wallpaper> {
    let mut wallpaper = Wallpaper::default();
    let (mut dark, mut bright) = (None, None);
    let table = r.entries(path, value, |r, key, full, value| {
        match key {
            "image" => {
                wallpaper.image = r.check(
                    full,
                    value
                        .as_str()
                        .filter(|text| is_sha(text))
                        .map(str::to_owned),
                );
            }
            "data" => wallpaper.data = r.check(full, value.as_str().and_then(decode)),
            "area" => wallpaper.area = r.word(full, value).unwrap_or(wallpaper.area),
            "fit" => wallpaper.fit = r.word(full, value).unwrap_or(wallpaper.fit),
            "dim" => wallpaper.dim = r.float(full, value, 0.0..=0.9).unwrap_or(wallpaper.dim),
            "blur" => wallpaper.blur = r.int(full, value, 0..=40).unwrap_or(wallpaper.blur),
            "video" => wallpaper.video = r.check(full, value.as_bool()).unwrap_or(false),
            "animate" => {
                wallpaper.animate = r.check(full, value.as_bool()).unwrap_or(wallpaper.animate);
            }
            "surfaces" => {
                wallpaper.surfaces = r
                    .float(full, value, 0.3..=1.0)
                    .unwrap_or(wallpaper.surfaces);
            }
            "zoom" => {
                wallpaper.zoom = r
                    .float(full, value, f64::from(ZOOM.0)..=f64::from(ZOOM.1))
                    .unwrap_or(wallpaper.zoom);
            }
            "x" => wallpaper.focus.0 = r.fine(full, value).unwrap_or(wallpaper.focus.0),
            "y" => wallpaper.focus.1 = r.fine(full, value).unwrap_or(wallpaper.focus.1),
            "darkest" => dark = r.color(full, value),
            "brightest" => bright = r.color(full, value),
            _ => return false,
        }
        true
    });
    wallpaper.tones = dark.zip(bright).map(|(dark, bright)| Tones {
        dark: dark.with_alpha(255),
        bright: bright.with_alpha(255),
    });
    table.then_some(wallpaper)
}

fn gradient(r: &mut Reader, path: &[&str], value: &Value) -> Option<Gradient> {
    let (mut from, mut to, mut angle) = (None, None, 180);
    let table = r.entries(path, value, |r, key, full, value| {
        match key {
            "from" => from = r.color(full, value),
            "to" => to = r.color(full, value),
            "angle" => angle = r.int(full, value, 0..=359).unwrap_or(angle),
            _ => return false,
        }
        true
    });
    if table && (value.get("from").is_none() || value.get("to").is_none()) {
        r.skip(path);
    }
    Some(Gradient {
        from: from?,
        to: to?,
        angle,
    })
}

fn layout_key(
    r: &mut Reader,
    layout: &mut Layout,
    key: &str,
    full: &[&str],
    value: &Value,
) -> bool {
    match key {
        "panels" => layout.panels = r.word(full, value),
        "gap" => layout.gap = r.int(full, value, 0..=24),
        "server-list" => layout.server_list = r.word(full, value),
        "member-list" => layout.member_list = r.word(full, value),
        "channel-list-width" => layout.channel_list_width = r.int(full, value, 180..=360),
        "member-list-width" => layout.member_list_width = r.int(full, value, 180..=360),
        "chat-max-width" => layout.chat_max_width = r.int(full, value, 640..=1600),
        "messages" => layout.messages = r.word(full, value),
        "hide" => hide(r, &mut layout.hide, full, value),
        "header" => {
            r.entries(full, value, |r, key, full, value| {
                (key == "height")
                    .then(|| layout.header_height = r.int(full, value, 40..=64))
                    .is_some()
            });
        }
        "composer" => {
            r.entries(full, value, |r, key, full, value| {
                (key == "floating")
                    .then(|| layout.floating_composer = r.check(full, value.as_bool()))
                    .is_some()
            });
        }
        _ => return false,
    }
    true
}

fn hide(r: &mut Reader, hide: &mut Vec<&'static str>, path: &[&str], value: &Value) {
    let Some(names) = r.check(path, value.as_array()) else {
        return;
    };
    if names.len() > MAX_HIDE {
        r.skip(path);
    }
    let mut kept = Vec::new();
    for name in names.iter().take(MAX_HIDE) {
        let Some(name) = name.as_str() else {
            r.skip(path);
            continue;
        };
        match HIDEABLE.iter().find(|known| **known == name) {
            Some(known) if !hide.contains(known) => hide.push(known),
            Some(_) => {}
            None => {
                r.list(&format!("{}.{name}", path.join(".")));
                kept.push(Value::String(name.to_owned()));
            }
        }
    }
    if !kept.is_empty() {
        keep(&mut r.kept, path, Value::Array(kept));
    }
}

struct Out {
    text: String,
    trailing: String,
}

impl Out {
    fn section(
        &mut self,
        name: &str,
        lines: &[(&str, String)],
        kept: Option<&Value>,
        nested: &[&str],
    ) {
        let kept: Vec<(&String, &Value)> = kept
            .and_then(Value::as_table)
            .into_iter()
            .flatten()
            .filter(|(key, _)| !nested.contains(&key.as_str()))
            .collect();
        if lines.is_empty() && kept.is_empty() {
            return;
        }
        let _ = writeln!(self.text, "\n[{name}]");
        for (key, value) in lines {
            let _ = writeln!(self.text, "{} = {value}", bare(key));
        }
        for (key, value) in kept {
            let _ = writeln!(self.text, "{} = {value}", bare(key));
        }
    }
}

fn bare(key: &str) -> String {
    if !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        key.to_owned()
    } else {
        quoted(key)
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn color(color: Color) -> String {
    quoted(&color.to_hex())
}

fn number(value: impl Display) -> String {
    value.to_string()
}

fn float(value: f32) -> String {
    format!("{:.2}", f64::from(value))
}

fn fine(value: f32) -> String {
    format!("{:.4}", f64::from(value))
}

fn pair<T>(
    lines: &mut Vec<(&'static str, String)>,
    key: &'static str,
    value: Option<T>,
    show: impl Fn(T) -> String,
) {
    if let Some(value) = value {
        lines.push((key, show(value)));
    }
}

fn head(theme: &Theme, tables: &[&str]) -> Out {
    let mut out = Out {
        text: format!("{HEADER}\nplumecord-theme = {FORMAT}\n"),
        trailing: String::new(),
    };
    let _ = writeln!(out.text, "name = {}", quoted(&theme.name));
    if let Some(author) = &theme.author {
        let _ = writeln!(out.text, "author = {}", quoted(author));
    }
    if let Some(description) = &theme.description {
        let _ = writeln!(out.text, "description = {}", quoted(description));
    }
    if let Some(base) = theme.base {
        let _ = writeln!(out.text, "base = {}", quoted(base.word()));
    }
    for (key, value) in &theme.kept {
        if tables.contains(&key.as_str()) || SECTIONS.contains(&key.as_str()) {
            continue;
        }
        if value.is_table() {
            let _ = writeln!(out.trailing, "\n[{}]", bare(key));
            for (inner, value) in value.as_table().into_iter().flatten() {
                let _ = writeln!(out.trailing, "{} = {value}", bare(inner));
            }
        } else {
            let _ = writeln!(out.text, "{} = {value}", bare(key));
        }
    }
    out
}

#[must_use]
pub fn write_shared(theme: &Theme, image: Option<&[u8]>) -> String {
    let kept = |path: &[&str]| kept_at(theme, path);
    let tables: Vec<&str> = color_tables().collect();
    let mut out = head(theme, &tables);
    for table in &tables {
        let lines: Vec<(&str, String)> = COLORS
            .iter()
            .filter_map(|slot| {
                let (owner, key) = slot.split_once('.')?;
                let value = theme.colors.get(*slot)?;
                (owner == *table).then(|| (key, color(*value)))
            })
            .collect();
        out.section(table, &lines, kept(&[table]), &[]);
    }
    let tokens: Vec<(&str, String)> = theme
        .tokens
        .iter()
        .map(|(name, value)| (name.as_str(), color(*value)))
        .collect();
    out.section("tokens", &tokens, kept(&["tokens"]), &[]);

    let mut shape = Vec::new();
    pair(&mut shape, "radius", theme.radius, float);
    out.section("shape", &shape, kept(&["shape"]), &["corners"]);
    let corners: Vec<(&str, String)> = CORNERS
        .iter()
        .filter_map(|key| theme.corners.get(*key).map(|px| (*key, number(px))))
        .collect();
    out.section("shape.corners", &corners, kept(&["shape", "corners"]), &[]);

    let mut kind = Vec::new();
    pair(&mut kind, "font", theme.font.as_deref(), quoted);
    pair(&mut kind, "code-font", theme.code_font.as_deref(), quoted);
    pair(&mut kind, "size", theme.size, number);
    out.section("type", &kind, kept(&["type"]), &[]);

    let mut density = Vec::new();
    pair(&mut density, "messages", theme.density_messages, |v| {
        quoted(v.word())
    });
    pair(&mut density, "lists", theme.density_lists, |v| {
        quoted(v.word())
    });
    out.section("density", &density, kept(&["density"]), &[]);

    if image.is_none() {
        wallpaper_section(&mut out, theme, None, kept(&["wallpaper"]));
    }

    out.section(
        "effects",
        &[],
        kept(&["effects"]),
        &["accent-gradient", "background-gradient"],
    );
    for (key, gradient) in [
        ("accent-gradient", theme.accent_gradient),
        ("background-gradient", theme.background_gradient),
    ] {
        let mut lines = Vec::new();
        if let Some(gradient) = gradient {
            lines.push(("from", color(gradient.from)));
            lines.push(("to", color(gradient.to)));
            lines.push(("angle", number(gradient.angle)));
        }
        out.section(
            &format!("effects.{key}"),
            &lines,
            kept(&["effects", key]),
            &[],
        );
    }

    layout_sections(&mut out, theme);

    let mut text = out.text;
    text.push_str(&out.trailing);
    if image.is_some() {
        let mut last = Out {
            text,
            trailing: String::new(),
        };
        wallpaper_section(&mut last, theme, image, kept(&["wallpaper"]));
        text = last.text;
    }
    text
}

fn kept_at<'t>(theme: &'t Theme, path: &[&str]) -> Option<&'t Value> {
    let (first, rest) = path.split_first()?;
    rest.iter()
        .try_fold(theme.kept.get(*first)?, |value, key| value.get(*key))
}

fn layout_sections(out: &mut Out, theme: &Theme) {
    let layout = &theme.layout;
    let mut lines = Vec::new();
    pair(&mut lines, "panels", layout.panels, |v| quoted(v.word()));
    pair(&mut lines, "gap", layout.gap, number);
    pair(&mut lines, "server-list", layout.server_list, |v| {
        quoted(v.word())
    });
    pair(&mut lines, "member-list", layout.member_list, |v| {
        quoted(v.word())
    });
    pair(
        &mut lines,
        "channel-list-width",
        layout.channel_list_width,
        number,
    );
    pair(
        &mut lines,
        "member-list-width",
        layout.member_list_width,
        number,
    );
    pair(&mut lines, "chat-max-width", layout.chat_max_width, number);
    pair(&mut lines, "messages", layout.messages, |v| {
        quoted(v.word())
    });
    let mut hide: Vec<Value> = layout
        .hide
        .iter()
        .map(|name| Value::String((*name).to_owned()))
        .collect();
    hide.extend(
        kept_at(theme, &["layout", "hide"])
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .cloned(),
    );
    if !hide.is_empty() {
        lines.push(("hide", Value::Array(hide).to_string()));
    }
    out.section(
        "layout",
        &lines,
        kept_at(theme, &["layout"]),
        &["hide", "header", "composer"],
    );
    let mut header = Vec::new();
    pair(&mut header, "height", layout.header_height, number);
    out.section(
        "layout.header",
        &header,
        kept_at(theme, &["layout", "header"]),
        &[],
    );
    let mut composer = Vec::new();
    pair(&mut composer, "floating", layout.floating_composer, number);
    out.section(
        "layout.composer",
        &composer,
        kept_at(theme, &["layout", "composer"]),
        &[],
    );
}

fn wallpaper_section(out: &mut Out, theme: &Theme, image: Option<&[u8]>, kept: Option<&Value>) {
    let Some(wallpaper) = &theme.wallpaper else {
        return;
    };
    let mut lines = Vec::new();
    pair(&mut lines, "image", wallpaper.image.as_deref(), quoted);
    if wallpaper.video {
        lines.push(("video", "true".to_owned()));
    }
    lines.push(("area", quoted(wallpaper.area.word())));
    lines.push(("fit", quoted(wallpaper.fit.word())));
    lines.push(("dim", float(wallpaper.dim)));
    lines.push(("blur", number(wallpaper.blur)));
    lines.push(("surfaces", float(wallpaper.surfaces)));
    let framed = (wallpaper.zoom, wallpaper.focus) != (1.0, (0.5, 0.5));
    if wallpaper.fit == Fit::Custom || framed {
        lines.push(("zoom", float(wallpaper.zoom)));
        lines.push(("x", fine(wallpaper.focus.0)));
        lines.push(("y", fine(wallpaper.focus.1)));
    }
    if !wallpaper.animate {
        lines.push(("animate", "false".to_owned()));
    }
    if let Some(tones) = wallpaper.tones {
        lines.push(("darkest", color(tones.dark)));
        lines.push(("brightest", color(tones.bright)));
    }
    let start = out.text.len();
    out.section("wallpaper", &lines, kept, &[]);
    if let Some(image) = image
        && out.text.len() > start
    {
        let _ = writeln!(out.text, "data = {}", quoted(&STANDARD.encode(image)));
    }
}
