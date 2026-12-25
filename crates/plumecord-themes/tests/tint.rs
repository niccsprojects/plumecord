use phoenix_themes::{ThemeMode, ThemeSpec};
use plumecord_themes::tint::{DEFAULT, color, is_neutral, sheet, tint};
use plumecord_themes::tokens::{DARK, TOKENS};
use plumecord_themes::{Color, phoenix_default};

fn shown(pick: &str, mode: ThemeMode, token: &str) -> Option<Color> {
    ThemeSpec::parse_css(&sheet(color(pick).unwrap()))
        .resolve(mode)
        .tokens
        .get(token)
        .copied()
}

fn near(a: Color, b: Color, by: u8) -> bool {
    [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
        .into_iter()
        .all(|(a, b)| a.abs_diff(b) <= by)
}

#[test]
fn hex_is_read_with_or_without_the_hash() {
    assert_eq!(color("5865F2"), Some(Color::rgb(0x58, 0x65, 0xf2)));
    assert_eq!(color(" #5865f2 "), Some(Color::rgb(0x58, 0x65, 0xf2)));
    assert_eq!(color(DEFAULT), Some(Color::rgb(0x31, 0x33, 0x38)));
    for bad in [
        "",
        "#",
        "fff",
        "5865f2ff",
        "5865g2",
        "rgb(1,2,3)",
        "58 65f2",
    ] {
        assert_eq!(color(bad), None, "{bad}");
    }
}

#[test]
fn the_pick_becomes_the_base_surface() {
    let pick = color("5865f2").unwrap();
    let base = shown("5865f2", ThemeMode::Dark, "background-base-lower").unwrap();
    assert!(near(base, pick, 1), "{base:?}");
    let light = shown("e3d5ff", ThemeMode::Light, "background-base-lower").unwrap();
    assert_ne!(
        light,
        phoenix_default("background-base-lower", ThemeMode::Light).unwrap()
    );
}

#[test]
fn surfaces_keep_their_distance_and_take_the_hue() {
    let pick = color("2b4a3f").unwrap().to_hsla();
    let lightness = |token: &str| {
        let default = phoenix_default(token, ThemeMode::Dark).unwrap().to_hsla().l;
        let tinted = shown("2b4a3f", ThemeMode::Dark, token).unwrap().to_hsla();
        assert!((tinted.h - pick.h).abs() < 0.02, "{token} hue {}", tinted.h);
        (default, tinted.l)
    };
    let (lowest, lowest_tinted) = lightness("background-base-lowest");
    let (lower, lower_tinted) = lightness("background-base-lower");
    let (high, high_tinted) = lightness("background-surface-high");
    assert!(lowest_tinted < lower_tinted && lower_tinted < high_tinted);
    assert!(((lower - lowest) - (lower_tinted - lowest_tinted)).abs() < 0.01);
    assert!(((high - lower) - (high_tinted - lower_tinted)).abs() < 0.01);
    assert!((lower_tinted - pick.l).abs() < 0.01);
}

#[test]
fn the_default_color_keeps_discords_look() {
    for token in [
        "background-base-lowest",
        "background-base-lower",
        "background-base-low",
        "text-muted",
        "interactive-text-default",
    ] {
        let default = phoenix_default(token, ThemeMode::Dark).unwrap();
        let tinted = shown(DEFAULT, ThemeMode::Dark, token).unwrap();
        assert!(near(tinted, default, 3), "{token}: {tinted:?} {default:?}");
    }
}

#[test]
fn colors_that_are_not_grey_stay_discords() {
    let css = sheet(color("5865f2").unwrap());
    for token in [
        "background-brand",
        "text-feedback-critical",
        "white",
        "black",
    ] {
        assert!(!css.contains(&format!("--{token}:")), "{token}");
    }
    assert!(!is_neutral(Color::WHITE));
    assert!(!is_neutral(Color::rgb(0, 0, 0)));
    assert!(!is_neutral(Color::rgb(0x58, 0x65, 0xf2)));
    assert!(is_neutral(Color::rgb(0x32, 0x33, 0x39)));
}

#[test]
fn alpha_is_kept() {
    let (name, default) = TOKENS
        .iter()
        .zip(DARK)
        .map(|(name, packed)| (*name, Color::from_rgba_u32(packed)))
        .find(|(_, color)| color.a != 255 && color.a != 0 && is_neutral(*color))
        .expect("a translucent grey token");
    let tinted = shown("5865f2", ThemeMode::Dark, name).unwrap();
    assert_eq!(tinted.a, default.a, "{name}");
    assert_ne!(tinted.with_alpha(255), default.with_alpha(255), "{name}");
}

#[test]
fn lightness_stops_at_black_and_white() {
    let base = Color::rgb(0x32, 0x33, 0x39);
    let bright = tint(Color::rgb(0xf3, 0xf3, 0xf4), color("f0e0ff").unwrap(), base);
    assert_eq!(bright, Color::WHITE);
    let dark = tint(Color::rgb(0x12, 0x12, 0x14), color("050505").unwrap(), base);
    assert_eq!(dark, Color::rgb(0, 0, 0));
}

#[test]
fn the_sheet_is_literal_css() {
    let css = sheet(color("5865f2").unwrap());
    for banned in ["var(", "url(", "@import", "calc(", "\\"] {
        assert!(!css.contains(banned), "{banned}");
    }
    let spec = ThemeSpec::parse_css(&css);
    let dark = spec.resolve(ThemeMode::Dark).tokens.len();
    let light = spec.resolve(ThemeMode::Light).tokens.len();
    assert!(dark > 100 && light > 100, "{dark} {light}");
    assert!(css.lines().all(|line| {
        line == ".theme-dark {"
            || line == ".theme-light {"
            || line == "}"
            || (line.starts_with("  --") && line.ends_with(';') && line.contains(": #"))
    }));
}
