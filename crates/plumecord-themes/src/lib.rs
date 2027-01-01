#![forbid(unsafe_code)]

pub mod accounts;
mod anim;
pub mod builtin;
pub mod code;
pub mod compile;
pub mod derive;
pub mod emoji;
pub mod emoji_codes;
pub mod emoji_glyphs;
pub mod emoji_names;
pub mod emoji_picture;
pub mod framing;
pub mod link;
pub mod mapping;
pub mod player;
mod scene;
pub mod slots;
pub mod song;
pub mod store;
pub mod text;
pub mod theme;
pub mod tint;
pub mod tokens;
pub mod video;
pub mod wallpaper;
pub mod wallpaper_engine;

pub use phoenix_themes::{Color, ThemeMode};
pub use text::shown;

#[must_use]
pub fn is_token(name: &str) -> bool {
    tokens::TOKENS.binary_search(&name).is_ok()
}

#[must_use]
pub fn phoenix_default(name: &str, mode: ThemeMode) -> Option<Color> {
    let index = tokens::TOKENS.binary_search(&name).ok()?;
    let table = match mode {
        ThemeMode::Dark => &tokens::DARK,
        ThemeMode::Light => &tokens::LIGHT,
    };
    Some(Color::from_rgba_u32(table[index]))
}
