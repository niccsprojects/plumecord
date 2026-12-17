use std::fmt::Write as _;

use crate::emoji_names::{NAMES, STEMS};
use crate::imports::EMOJI_SETS;

pub const HOST: &str = "mwittrien.github.io";
pub const CATEGORIES: [&str; 8] = [
    "people", "nature", "food", "activity", "travel", "objects", "symbols", "flags",
];
pub const MAX_IMAGE: usize = 256 * 1024;
pub const MAX_CACHE: u64 = 128 << 20;
pub const MAX_SIDE: u32 = 160;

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
pub fn set(name: &str) -> Option<&'static str> {
    EMOJI_SETS.iter().copied().find(|known| *known == name)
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
