use std::collections::HashSet;

use phoenix_themes::ThemeSpec;
use plumecord_themes::builtin::{BUILT_IN, built_in};
use plumecord_themes::compile::{COMPILER, Caps, MAX_RULES, compile, header, shown};
use plumecord_themes::derive::{contrast, low_contrast, resolve};
use plumecord_themes::theme::{FORMAT, Panels, Theme, parse, write};
use plumecord_themes::{Color, ThemeMode, tokens};

const SHA: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";
const TEXT: [&str; 10] = [
    "text-default",
    "text-strong",
    "text-muted",
    "text-subtle",
    "text-link",
    "channels-default",
    "chat-text-muted",
    "interactive-text-default",
    "input-text-default",
    "input-placeholder-text-default",
];
const SURFACES: [&str; 9] = [
    "chat-background-default",
    "background-base-low",
    "background-base-lower",
    "background-base-lowest",
    "background-surface-high",
    "background-surface-higher",
    "background-surface-highest",
    "card-background-default",
    "modal-background",
];
const AREAS: [&str; 8] = [
    "chat.header",
    "chat.input",
    "sidebar.header",
    "sidebar.user-panel",
    "member-list.background",
    "settings.background",
    "settings.sidebar",
    "titlebar.background",
];
const ON_ACCENT: [(&str, &str); 3] = [
    (
        "control-primary-text-default",
        "control-primary-background-default",
    ),
    (
        "control-primary-text-hover",
        "control-primary-background-hover",
    ),
    (
        "control-primary-text-active",
        "control-primary-background-active",
    ),
];
const AA: f32 = 4.5;

const fn none(_: &str) -> Option<String> {
    None
}

fn themes() -> Vec<(&'static str, Theme)> {
    BUILT_IN
        .iter()
        .map(|built_in| (built_in.slug, parse(built_in.toml.as_bytes()).unwrap()))
        .collect()
}

fn at(table: &[u32; tokens::TOKENS.len()], name: &str) -> Color {
    Color::from_rgba_u32(table[tokens::TOKENS.binary_search(&name).unwrap()])
}

fn flat(over: Color, under: Color) -> Color {
    under
        .with_alpha(255)
        .mix(over.with_alpha(255), f32::from(over.a) / 255.0)
}

#[test]
fn built_ins_parse_without_problems() {
    let themes = themes();
    assert_eq!(
        themes
            .iter()
            .map(|(_, theme)| theme.name.as_str())
            .collect::<Vec<_>>(),
        NAMES
    );
    for (slug, theme) in &themes {
        assert!(theme.skipped.is_empty(), "{slug}: {:?}", theme.skipped);
        assert!(theme.unknown.is_empty(), "{slug}: {:?}", theme.unknown);
        let shown = shown(theme, &Caps::ALL, &none);
        assert!(shown.lines().is_empty(), "{slug}: {:?}", shown.lines());
        assert!(theme.wallpaper.is_none(), "{slug}");
        assert!(theme.font.is_none() && theme.code_font.is_none(), "{slug}");
        assert!(
            theme.author.is_some() && theme.description.is_some(),
            "{slug}"
        );
    }
}

#[test]
fn built_ins_have_no_low_contrast_pairs() {
    for (slug, theme) in themes() {
        assert_eq!(low_contrast(&theme, None), Vec::new(), "{slug}");
        let table = resolve(&theme);
        let chat = at(&table, "chat-background-default").with_alpha(255);
        let mut backs: Vec<(String, Color)> = SURFACES
            .iter()
            .map(|name| ((*name).to_owned(), flat(at(&table, name), chat)))
            .collect();
        for area in AREAS {
            let color = theme.colors.get(area).copied().unwrap();
            backs.push((area.to_owned(), flat(color, chat)));
        }
        for front in TEXT {
            for (back, color) in &backs {
                let ratio = contrast(flat(at(&table, front), *color), *color);
                assert!(ratio >= AA, "{slug}: {front} on {back} is {ratio:.2}");
            }
        }
        for (front, back) in ON_ACCENT {
            let ratio = contrast(at(&table, front), at(&table, back));
            assert!(ratio >= AA, "{slug}: {front} on {back} is {ratio:.2}");
        }
        let pill = flat(at(&table, "mention-background"), chat);
        let ratio = contrast(at(&table, "mention-foreground"), pill);
        assert!(ratio >= AA, "{slug}: mention pill is {ratio:.2}");
        let danger = at(&table, "control-critical-primary-background-default");
        let ratio = contrast(at(&table, "control-critical-primary-text-default"), danger);
        assert!(ratio >= AA, "{slug}: danger button is {ratio:.2}");
        for status in ["online", "idle", "dnd", "offline"] {
            let dot = at(&table, &format!("icon-status-{status}"));
            let ratio = contrast(dot, at(&table, "background-base-lower"));
            assert!(ratio >= 3.0, "{slug}: {status} dot is {ratio:.2}");
        }
        for feedback in ["critical", "warning", "positive", "info"] {
            let front = at(&table, &format!("text-feedback-{feedback}"));
            let ratio = contrast(front, chat);
            assert!(ratio >= AA, "{slug}: {feedback} text is {ratio:.2}");
        }
    }
}

#[test]
fn amoled_is_true_black() {
    let theme = built_in("amoled").unwrap();
    let black = Color::rgb(0, 0, 0);
    for area in [
        "chat.background",
        "sidebar.background",
        "server-list.background",
        "member-list.background",
    ] {
        assert_eq!(theme.colors.get(area), Some(&black), "{area}");
    }
    let table = resolve(&theme);
    for name in [
        "chat-background-default",
        "background-base-low",
        "background-base-lower",
        "background-base-lowest",
        "app-frame-background",
    ] {
        assert_eq!(at(&table, name), black, "{name}");
    }
    let css = compile(&theme, SHA, &none);
    assert!(css.contains("#member-list-aside { background: #000000; }"));
    let raised = at(&table, "background-surface-high");
    assert_ne!(raised, black);
    assert!(contrast(raised, black) < 1.15, "{}", raised.to_hex());
}

#[test]
fn built_ins_compile_and_read_back() {
    for (slug, theme) in themes() {
        assert_eq!(parse(write(&theme).as_bytes()).unwrap(), theme, "{slug}");
        let css = compile(&theme, SHA, &none);
        assert_eq!(header(&css), Some((FORMAT, COMPILER, SHA.to_owned())));
        let spec = ThemeSpec::parse_css(&css);
        let table = resolve(&theme);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let resolved = spec.resolve(mode);
            for name in tokens::TOKENS {
                assert_eq!(
                    resolved.tokens.get(name),
                    Some(&at(&table, name)),
                    "{slug}: {name}"
                );
            }
            assert_eq!(resolved.radius_scale, theme.radius, "{slug}");
        }
        let problems = spec.elements().problems;
        assert!(problems.is_empty(), "{slug}: {problems:?}");
    }
}
