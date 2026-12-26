use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use phoenix_themes::ThemeSpec;
use plumecord_themes::compile::compile;
use plumecord_themes::slots::{COLORS, CORNERS, HIDEABLE};
use plumecord_themes::theme::{Theme, parse};
use plumecord_themes::{ThemeMode, tokens};

const SHA: &str = "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12";

fn all(family: &str) -> Option<String> {
    (!family.is_empty()).then(|| family.to_owned())
}

fn read(text: &str) -> Theme {
    parse(text.as_bytes()).unwrap()
}

fn fixture(name: &str) -> Theme {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/themes")
        .join(name)
        .join("theme.toml");
    parse(&fs::read(path).unwrap()).unwrap()
}

fn everything() -> Theme {
    let mut text = String::from("plumecord-theme = 1\nname = \"All\"\n");
    let mut table = "";
    for (index, key) in COLORS.iter().enumerate() {
        let (owner, name) = key.split_once('.').unwrap();
        if owner != table {
            let _ = writeln!(text, "[{owner}]");
            table = owner;
        }
        let _ = writeln!(
            text,
            "{name} = \"#{:02x}{:02x}40\"",
            index * 4,
            250 - index * 3
        );
    }
    text.push_str("[shape]\nradius = 1.5\n[shape.corners]\n");
    for name in CORNERS {
        let _ = writeln!(text, "{name} = 12");
    }
    let hide: Vec<String> = HIDEABLE.iter().map(|name| format!("\"{name}\"")).collect();
    let _ = write!(
        text,
        "[layout]\npanels = \"floating\"\ngap = 10\nserver-list = \"right\"\nmember-list = \"left\"\nchannel-list-width = 200\nmember-list-width = 300\nchat-max-width = 900\nmessages = \"compact\"\nhide = [{}]\n[layout.header]\nheight = 56\n[layout.composer]\nfloating = true\n",
        hide.join(", ")
    );
    read(&text)
}

#[test]
fn compiled_theme_reads_back_in_sunbird() {
    for name in ["palette-only", "full", "layout", "hostile"] {
        let css = compile(&fixture(name), SHA, &all);
        let spec = ThemeSpec::parse_css(&css);
        let dark = spec.resolve(ThemeMode::Dark);
        for token in tokens::TOKENS {
            assert!(dark.tokens.contains_key(token), "{name}: {token}");
        }
        let problems = spec.elements().problems;
        assert!(problems.is_empty(), "{name}: {problems:?}");
    }
    let everything = compile(&everything(), SHA, &all);
    let problems = ThemeSpec::parse_css(&everything).elements().problems;
    assert!(problems.is_empty(), "{problems:?}");
    let radius = ThemeSpec::parse_css(&everything)
        .resolve(ThemeMode::Dark)
        .radius_scale;
    assert_eq!(radius, Some(1.5));
}
