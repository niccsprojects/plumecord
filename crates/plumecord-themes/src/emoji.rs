use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::emoji_codes::{CODES, MARKED};
use crate::emoji_names::{STEMS, UNNAMED};
use crate::emoji_picture::Picture;
use crate::wallpaper::{PNG, png_header};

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
const SIDE: f32 = 36.0;
const MARK: f32 = 1.0 / 262_144.0;
const SET_BITS: usize = 4;
const JOINER: char = '\u{200d}';
const PICTURE: char = '\u{fe0f}';
const BASE: &str = "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/";

fn found(table: &'static [(&str, &str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by_key(&key, |&(known, _)| known)
        .ok()
        .map(|at| table[at].1)
}

fn row(stem: &str) -> Option<(&'static str, u8)> {
    let at = STEMS
        .binary_search_by_key(&stem, |&(known, ..)| known)
        .ok()?;
    let (_, name, category) = STEMS[at];
    Some((name, category))
}

#[must_use]
pub fn category(name: &str) -> Option<&'static str> {
    let (known, category) = row(found(CODES, name)?)?;
    CATEGORIES
        .get(usize::from(category))
        .copied()
        .filter(|_| known == name)
}

#[must_use]
pub fn name(stem: &str) -> Option<&'static str> {
    row(stem).map(|(name, _)| name)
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
        (row(&stem).is_some() || found(UNNAMED, &stem).is_some())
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
    let small = |side| (1..=MAX_SIDE).contains(&side);
    bytes.starts_with(PNG)
        && png_header(bytes).is_some_and(|(width, height)| small(width) && small(height))
}

fn mark(stem: &str, set: &str) -> Option<u16> {
    let at = STEMS
        .binary_search_by_key(&stem, |&(known, ..)| known)
        .ok()?;
    let set = SETS.iter().position(|known| *known == set)?;
    u16::try_from((at << SET_BITS | set) + 1).ok()
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole number that fits, as checked"
)]
pub fn marked(side: f32) -> Option<(&'static str, &'static str)> {
    let mark = (side - SIDE) / MARK;
    if !(1.0..=f32::from(u16::MAX)).contains(&mark) || mark.fract() != 0.0 {
        return None;
    }
    let mark = usize::from(mark as u16) - 1;
    let set = SETS.get(mark & ((1 << SET_BITS) - 1))?;
    STEMS
        .get(mark >> SET_BITS)
        .map(|&(_, name, _)| (*set, name))
}

#[must_use]
pub fn svg(picture: &Picture, stem: &str, set: &str) -> Option<String> {
    let png = picture.shared()?;
    let side = f32::from(mark(stem, set)?).mul_add(MARK, SIDE);
    let mut out = String::with_capacity(png.len().div_ceil(3) * 4 + 320);
    out.push_str(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" ",
    );
    let _ = write!(out, "width=\"{side}\" height=\"{side}\" ");
    out.push_str(
        "viewBox=\"0 0 36 36\"><image width=\"36\" height=\"36\" \
         xlink:href=\"data:image/png;base64,",
    );
    STANDARD.encode_string(png, &mut out);
    out.push_str("\"/></svg>");
    Some(out)
}
