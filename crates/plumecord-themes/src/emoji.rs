use std::fmt::Write as _;

use crate::emoji_codes::{CODES, MARKED};
use crate::emoji_names::{NAMES, STEMS, UNNAMED};

pub const HOST: &str = "mwittrien.github.io";
pub const SETS: [&str; 13] = [
    "Apple",
    "BlobMoji",
    "Facebook",
    "Google",
    "Huawei",
    "JoyPixels",
    "Microsoft",
    "Microsoft-3D",
    "OpenMoji",
    "Samsung",
    "Samsung-Old",
    "Toss",
    "WhatsApp",
];
pub const CATEGORIES: [&str; 8] = [
    "people", "nature", "food", "activity", "travel", "objects", "symbols", "flags",
];
pub const MAX_IMAGE: usize = 256 * 1024;
pub const MAX_CACHE: u64 = 128 << 20;
pub const MAX_SIDE: u32 = 160;

const LONGEST: usize = 12;
const JOINER: char = '\u{200d}';
const PICTURE: char = '\u{fe0f}';
const BASE: &str = "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/";
const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const IHDR: [u8; 8] = [0, 0, 0, 13, b'I', b'H', b'D', b'R'];
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn found(table: &'static [(&str, &str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by_key(&key, |&(known, _)| known)
        .ok()
        .map(|at| table[at].1)
}

#[must_use]
pub fn category(name: &str) -> Option<&'static str> {
    found(NAMES, name)
}

#[must_use]
pub fn name(stem: &str) -> Option<&'static str> {
    found(STEMS, stem)
}

#[must_use]
pub fn stem(surrogates: &str) -> String {
    let joined = surrogates.contains(JOINER);
    surrogates
        .chars()
        .filter(|&point| joined || point != PICTURE)
        .map(|point| format!("{:x}", u32::from(point)))
        .collect::<Vec<_>>()
        .join("-")
}

fn spelled(stem: &str) -> Option<String> {
    let mut points = stem
        .split('-')
        .map(|point| char::from_u32(u32::from_str_radix(point, 16).ok()?));
    let mut out = String::from(points.next()??);
    if MARKED.binary_search(&stem).is_ok() {
        out.push(PICTURE);
    }
    for point in points {
        out.push(point?);
    }
    Some(out)
}

#[must_use]
pub fn named(code: &str) -> Option<String> {
    spelled(found(CODES, code)?)
}

#[must_use]
pub fn leading(text: &str) -> Option<(String, usize)> {
    (0..LONGEST).rev().find_map(|last| {
        let (at, point) = text.char_indices().nth(last)?;
        let end = at + point.len_utf8();
        let stem = stem(&text[..end]);
        (found(STEMS, &stem).is_some() || found(UNNAMED, &stem).is_some())
            .then(|| spelled(&stem))
            .flatten()
            .map(|emoji| (emoji, end))
    })
}

#[must_use]
pub fn set(name: &str) -> Option<&'static str> {
    SETS.iter().copied().find(|known| *known == name)
}

#[must_use]
pub fn set_in_link(url: &str) -> Option<&'static str> {
    set(url.trim().strip_prefix(BASE)?.strip_suffix(".css")?)
}

#[must_use]
pub fn set_in_css(css: &str) -> Option<&'static str> {
    let mut text = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(open) = rest.find("/*") {
        text.push_str(&rest[..open]);
        text.push(' ');
        let after = &rest[open + 2..];
        rest = after.find("*/").map_or("", |close| &after[close + 2..]);
    }
    text.push_str(rest);
    let mut depth = 0_usize;
    text.split_inclusive([';', '{', '}']).find_map(|piece| {
        let top = depth == 0;
        match piece.as_bytes().last() {
            Some(b'{') => depth += 1,
            Some(b'}') => depth = depth.saturating_sub(1),
            _ => {}
        }
        if !top || piece.ends_with(['{', '}']) {
            return None;
        }
        set_in_link(import_url(piece.trim_end_matches(';').trim())?)
    })
}

fn import_url(head: &str) -> Option<&str> {
    let keyword = head.get(..7)?;
    let rest = &head[7..];
    if !keyword.eq_ignore_ascii_case("@import")
        || rest
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    let rest = rest.trim_start();
    if rest
        .get(..4)
        .is_some_and(|word| word.eq_ignore_ascii_case("url("))
    {
        let inner = rest[4..].trim_start();
        return quoted(inner).or_else(|| Some(inner[..inner.find(')')?].trim()));
    }
    quoted(rest)
}

fn quoted(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = &text[1..];
    Some(&inner[..inner.find(quote)?])
}

#[must_use]
pub fn image_url(set_name: &str, name: &str) -> Option<String> {
    let set = set(set_name)?;
    let category = category(name)?;
    name.bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_+-".contains(&byte))
        .then(|| {
            format!(
                "https://{HOST}/BetterDiscordAddons/Themes/EmojiReplace/emojis/{set}/{category}/{name}.png"
            )
        })
}

#[must_use]
pub fn is_png(bytes: &[u8]) -> bool {
    let side = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|side| side.try_into().ok())
            .map(u32::from_be_bytes)
            .is_some_and(|side| (1..=MAX_SIDE).contains(&side))
    };
    bytes.starts_with(&PNG) && bytes.get(8..16) == Some(&IHDR) && side(16) && side(20)
}

#[must_use]
pub fn svg(png: &[u8]) -> String {
    let mut out = String::with_capacity(png.len().div_ceil(3) * 4 + 256);
    out.push_str(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         viewBox=\"0 0 36 36\"><image width=\"36\" height=\"36\" xlink:href=\"data:image/png;base64,",
    );
    for chunk in png.chunks(3) {
        let word = chunk.iter().enumerate().fold(0_u32, |word, (at, &byte)| {
            word | u32::from(byte) << (16 - 8 * at)
        });
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(char::from(BASE64[(word >> (18 - 6 * at) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    let _ = write!(out, "\"/></svg>");
    out
}
