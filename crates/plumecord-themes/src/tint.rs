use std::fmt::Write as _;
use std::sync::OnceLock;

use phoenix_themes::Hsla;

use crate::Color;
use crate::tokens::{DARK, LIGHT, TOKENS};

pub const DEFAULT: &str = "313338";

const SHADES: usize = 100;
const DARK_BASE: usize = 69;
const LIGHT_BASE: usize = 2;

const NEUTRALS: [&str; SHADES] = [
    "ffffff", "fbfbfb", "f7f7f8", "f3f3f4", "efeff1", "ebeced", "e8e8ea", "e4e4e6", "e0e0e3",
    "dcdcdf", "d8d9dc", "d4d5d8", "d1d1d5", "cdcdd1", "c9cace", "c5c6ca", "c2c2c7", "bebec3",
    "babbc0", "b6b7bc", "b3b3b9", "afb0b6", "abacb2", "a8a8af", "a4a5ab", "a0a1a8", "9d9ea5",
    "999aa1", "96979e", "92939b", "8f9097", "8b8c94", "888991", "84858d", "81828a", "7d7e87",
    "7a7b83", "767780", "73747d", "70717a", "6c6d76", "696a73", "666770", "62636d", "5f606a",
    "5c5d67", "595a63", "555660", "52535d", "4f505a", "4d4e58", "4c4d56", "4a4b55", "494a53",
    "474851", "46474f", "44454d", "43434c", "41424a", "3f4048", "3e3f46", "3c3d45", "3b3c43",
    "393a41", "383940", "36373e", "35363c", "34343a", "323339", "313137", "2f3035", "2e2e34",
    "2c2d32", "2b2b31", "292a2f", "28282d", "27272c", "25262a", "242429", "222327", "212125",
    "202024", "1e1f22", "1d1d21", "1b1c1f", "1a1a1e", "19191c", "17181b", "161619", "151518",
    "131416", "121214", "101013", "0e0e10", "0c0c0e", "0a0a0c", "070709", "050506", "020203",
    "000000",
];

#[must_use]
pub fn color(text: &str) -> Option<Color> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::from_rgba_u32(rgb << 8 | 0xff))
}

fn neutral(shade: usize) -> Option<Color> {
    color(NEUTRALS.get(shade.checked_sub(1)?)?)
}

fn greys() -> &'static [Color] {
    static GREYS: OnceLock<Vec<Color>> = OnceLock::new();
    GREYS.get_or_init(|| (1..=SHADES).filter_map(neutral).collect())
}

#[must_use]
pub fn is_neutral(default: Color) -> bool {
    let opaque = default.with_alpha(255);
    opaque != Color::WHITE && opaque != Color::rgb(0, 0, 0) && greys().contains(&opaque)
}

#[must_use]
pub fn tint(default: Color, pick: Color, base: Color) -> Color {
    let pick = pick.to_hsla();
    Color::from_hsla(Hsla {
        h: pick.h,
        s: pick.s,
        l: pick.l + default.to_hsla().l - base.to_hsla().l,
        a: f32::from(default.a) / 255.0,
    })
}

#[must_use]
pub fn sheet(pick: Color) -> String {
    let mut css = String::new();
    for (class, table, base) in [
        (".theme-dark", &DARK, DARK_BASE),
        (".theme-light", &LIGHT, LIGHT_BASE),
    ] {
        let Some(base) = neutral(base) else {
            continue;
        };
        css.push_str(class);
        css.push_str(" {\n");
        for (name, packed) in TOKENS.iter().zip(table) {
            let default = Color::from_rgba_u32(*packed);
            if is_neutral(default) {
                let _ = writeln!(css, "  --{name}: {};", tint(default, pick, base).to_hex());
            }
        }
        css.push_str("}\n");
    }
    css
}
