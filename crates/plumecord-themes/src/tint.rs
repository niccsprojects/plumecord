use std::fmt::Write as _;

use phoenix_themes::Hsla;

use crate::Color;
use crate::tokens::{DARK, LIGHT, TOKENS};
use crate::web_primitives::PRIMITIVES;

pub const DEFAULT: &str = "313338";

const SHADES: usize = 100;
const DARK_BASE: usize = 69;
const LIGHT_BASE: usize = 2;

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
    let name = format!("neutral-{shade}");
    PRIMITIVES
        .iter()
        .find(|(known, _)| *known == name)
        .and_then(|(_, hex)| color(hex))
}

#[must_use]
pub fn is_neutral(default: Color) -> bool {
    let opaque = default.with_alpha(255);
    opaque != Color::WHITE
        && opaque != Color::rgb(0, 0, 0)
        && (1..=SHADES).any(|shade| neutral(shade) == Some(opaque))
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
    let greys: Vec<Color> = (1..=SHADES).filter_map(neutral).collect();
    let grey = |default: Color| {
        let opaque = default.with_alpha(255);
        opaque != Color::WHITE && opaque != Color::rgb(0, 0, 0) && greys.contains(&opaque)
    };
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
            if grey(default) {
                let _ = writeln!(css, "  --{name}: {};", tint(default, pick, base).to_hex());
            }
        }
        css.push_str("}\n");
    }
    css
}
