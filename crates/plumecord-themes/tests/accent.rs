use plumecord_themes::Color;
use plumecord_themes::derive::resolve;
use plumecord_themes::theme::{Base, Theme};
use plumecord_themes::tokens::{DARK, DARKER, LIGHT, MIDNIGHT, TOKENS};

const BLURPLE: u32 = 0x58_65_f2;
const KEPT: [&str; 11] = [
    "ansi-",
    "badge-expressive-",
    "badge-rare-",
    "chart-",
    "collectibles-",
    "control-expressive-",
    "expressive-",
    "logo-primary",
    "mobile-",
    "nitro-",
    "quest-",
];

fn accented(base: Base) -> Theme {
    let mut theme = Theme {
        base: Some(base),
        ..Theme::default()
    };
    theme
        .colors
        .insert("palette.accent".to_owned(), Color::rgb(0xd0, 0x40, 0x20));
    theme
}

#[test]
fn no_control_stays_blurple_under_an_accent() {
    for (base, table) in [
        (Base::Dark, &DARK),
        (Base::Darker, &DARKER),
        (Base::Midnight, &MIDNIGHT),
        (Base::Light, &LIGHT),
    ] {
        let resolved = resolve(&accented(base));
        let left: Vec<_> = TOKENS
            .iter()
            .zip(table.iter().zip(&resolved))
            .filter(|(name, (default, now))| {
                **default >> 8 == BLURPLE
                    && **now >> 8 == BLURPLE
                    && !KEPT.iter().any(|kept| name.starts_with(kept))
            })
            .map(|(name, _)| *name)
            .collect();
        assert!(left.is_empty(), "{base:?}: {left:?}");
    }
}

#[test]
fn translucent_controls_keep_their_strength() {
    let resolved = resolve(&accented(Base::Midnight));
    for name in ["reaction-background-reacted-default", "polls-voted-fill"] {
        let at = TOKENS.binary_search(&name).unwrap();
        assert_eq!(resolved[at] & 0xff, MIDNIGHT[at] & 0xff, "{name}");
        assert_eq!(resolved[at] >> 8, 0xd0_40_20, "{name}");
    }
}
