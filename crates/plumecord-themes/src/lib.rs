#![forbid(unsafe_code)]

mod color;
mod convert;
pub mod emoji;
pub mod emoji_names;
pub mod imports;
pub mod library;
pub mod read;
mod report;
mod scope;
pub mod tint;
pub mod tokens;
pub mod web_primitives;

pub use color::evaluate;
pub use convert::{ConvertError, Converted, LEGACY, SUNBIRD_ALIASES, cache_name, convert, shown};
pub use phoenix_themes::{Color, ThemeMode};
pub use report::Report;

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
    fn light_differs_from_dark() {
        let dark = phoenix_default("background-base-low", ThemeMode::Dark).unwrap();
        let light = phoenix_default("background-base-low", ThemeMode::Light).unwrap();
        assert_ne!(dark, light);
        assert_eq!(phoenix_default("background-primary", ThemeMode::Dark), None);
    }
}
