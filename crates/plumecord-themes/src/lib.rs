#![forbid(unsafe_code)]

mod anim;
pub mod builtin;
pub mod code;
pub mod compile;
pub mod derive;
pub mod emoji;
pub mod emoji_codes;
pub mod emoji_names;
pub mod framing;
pub mod link;
pub mod mapping;
pub mod player;
pub mod slots;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_sorted_and_unique() {
        assert!(tokens::TOKENS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn dark_brand_is_blurple() {
        assert_eq!(
            phoenix_default("background-brand", ThemeMode::Dark),
            Some(Color::rgb(0x58, 0x65, 0xf2))
        );
    }

    #[test]
    fn midnight_and_darker_are_discords_tables() {
        let at = |table: &[u32; tokens::TOKENS.len()], name: &str| {
            Color::from_rgba_u32(table[tokens::TOKENS.binary_search(&name).unwrap()]).to_hex()
        };
        for name in [
            "background-base-low",
            "background-base-lowest",
            "app-frame-background",
        ] {
            assert_eq!(at(&tokens::MIDNIGHT, name), "#000000", "{name}");
        }
        assert_eq!(at(&tokens::MIDNIGHT, "chat-background-default"), "#101013");
        assert_eq!(at(&tokens::DARKER, "background-base-low"), "#202024");
        assert_eq!(at(&tokens::DARKER, "background-brand"), "#5865f2");
    }

    #[test]
    fn light_differs_from_dark() {
        let dark = phoenix_default("background-base-low", ThemeMode::Dark).unwrap();
        let light = phoenix_default("background-base-low", ThemeMode::Light).unwrap();
        assert_ne!(dark, light);
        assert_eq!(phoenix_default("background-primary", ThemeMode::Dark), None);
    }
}
