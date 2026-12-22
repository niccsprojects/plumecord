use std::fmt::Write as _;

use plumecord_themes::Color;
use plumecord_themes::slots::{COLORS, CORNERS, HIDEABLE};
use plumecord_themes::theme::{
    Area, Base, Fit, FormatError, MAX_HIDE, MAX_TEXT, MAX_TOKENS, MemberList, Messages, Panels,
    SURFACES, Side, Spacing, Theme, Wallpaper, merge, parse, write, write_shared,
};
use plumecord_themes::{text, tokens};
use proptest::prelude::*;

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn full() -> String {
    let mut text = String::from(
        "plumecord-theme = 1\nname = \"Everything\"\nauthor = \"Plume\"\ndescription = \"Sets every key\"\nbase = \"midnight\"\n",
    );
    let mut table = "";
    for (index, slot) in COLORS.iter().enumerate() {
        let (owner, key) = slot.split_once('.').unwrap();
        if owner != table {
            let _ = writeln!(text, "\n[{owner}]");
            table = owner;
        }
        let _ = writeln!(text, "{key} = \"#{:02x}40{:02x}\"", index * 3, 255 - index);
    }
    text.push_str("\n[tokens]\nbackground-brand = \"#123456\"\ntext-link = \"#11223344\"\n");
    text.push_str("\n[shape]\nradius = 1.25\n\n[shape.corners]\n");
    for (index, key) in CORNERS.iter().enumerate() {
        let _ = writeln!(text, "{key} = {}", index * 4);
    }
    text.push_str(
        "\n[type]\nfont = \"Inter\"\ncode-font = \"JetBrains Mono\"\nsize = 110\n\n[density]\nmessages = \"tight\"\nlists = \"roomy\"\n",
    );
    let _ = writeln!(
        text,
        "\n[wallpaper]\nimage = \"{SHA}\"\narea = \"window\"\nfit = \"tile\"\ndim = 0.4\nblur = 10\nsurfaces = 0.7\nvideo = true"
    );
    text.push_str(
        "\n[effects.accent-gradient]\nfrom = \"#ff0000\"\nto = \"#0000ff\"\nangle = 45\n",
    );
    text.push_str(
        "\n[effects.background-gradient]\nfrom = \"#000000\"\nto = \"#202020\"\nangle = 200\n",
    );
    text.push_str(
        "\n[layout]\npanels = \"floating\"\ngap = 8\nserver-list = \"right\"\nmember-list = \"hidden\"\nchannel-list-width = 240\nmember-list-width = 260\nchat-max-width = 960\nmessages = \"compact\"\nhide = [\"channel-topic\", \"composer-gift\", \"titlebar-help\", \"user-panel-settings\"]\n\n[layout.header]\nheight = 52\n\n[layout.composer]\nfloating = true\n",
    );
    text
}

fn read(text: &str) -> Theme {
    parse(text.as_bytes()).unwrap()
}

#[test]
fn minimal_theme_reads() {
    let theme = read("plumecord-theme = 1\n");
    assert_eq!(theme.name, "Untitled theme");
    assert_eq!(theme.base, None);
    assert!(theme.colors.is_empty() && theme.skipped.is_empty() && theme.unknown.is_empty());
    let theme =
        read("\u{feff}plumecord-theme = 1\nname = \"Calm\"\n[palette]\naccent = \"#5865f2\"\n");
    assert_eq!(theme.name, "Calm");
    assert_eq!(theme.colors["palette.accent"], Color::rgb(0x58, 0x65, 0xf2));
}

#[test]
fn every_schema_key_round_trips() {
    let theme = read(&full());
    assert!(theme.skipped.is_empty(), "{:?}", theme.skipped);
    assert!(theme.unknown.is_empty(), "{:?}", theme.unknown);
    assert_eq!(theme.colors.len(), COLORS.len());
    assert_eq!(theme.corners.len(), CORNERS.len());
    assert_eq!(theme.base, Some(Base::Midnight));
    assert_eq!(theme.radius, Some(1.25));
    assert_eq!(theme.size, Some(110));
    assert_eq!(theme.density_messages, Some(Spacing::Tight));
    let wallpaper = theme.wallpaper.as_ref().unwrap();
    assert_eq!(wallpaper.image.as_deref(), Some(SHA));
    assert!(wallpaper.video && wallpaper.plays());
    assert_eq!(wallpaper.area, Area::Window);
    assert_eq!(
        (wallpaper.dim, wallpaper.blur, wallpaper.surfaces),
        (0.4, 10, 0.7)
    );
    assert_eq!(theme.accent_gradient.unwrap().angle, 45);
    let layout = &theme.layout;
    assert_eq!(layout.panels, Some(Panels::Floating));
    assert_eq!(layout.server_list, Some(Side::Right));
    assert_eq!(layout.member_list, Some(MemberList::Hidden));
    assert_eq!(layout.messages, Some(Messages::Compact));
    assert_eq!(layout.hide, HIDEABLE);
    assert_eq!(layout.header_height, Some(52));
    assert_eq!(layout.floating_composer, Some(true));
    let written = write(&theme);
    assert_eq!(read(&written), theme);
    assert_eq!(write(&read(&written)), written);
}

#[test]
fn a_new_wallpaper_covers_the_whole_window() {
    let fresh = Wallpaper::default();
    assert_eq!((fresh.area, fresh.fit), (Area::Window, Fit::Cover));
    assert_eq!(
        (fresh.surfaces, fresh.zoom, fresh.focus),
        (SURFACES, 1.0, (0.5, 0.5))
    );
    let bare = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\n"
    ));
    assert_eq!(bare.wallpaper.as_ref().unwrap().area, Area::Window);
    assert!(write(&bare).contains("area = \"window\"\n"));
    let saved = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\narea = \"chat\"\nfit = \"cover\"\ndim = 0.00\nblur = 0\nsurfaces = 0.80\n"
    ));
    let kept = saved.wallpaper.as_ref().unwrap();
    assert_eq!((kept.area, kept.surfaces), (Area::Chat, 0.8));
    assert_eq!(read(&write(&saved)), saved);
}

#[test]
fn custom_framing_round_trips() {
    let text = format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\nfit = \"custom\"\nzoom = 1.75\nx = 0.1234\ny = 1\n"
    );
    let theme = read(&text);
    assert!(theme.skipped.is_empty(), "{:?}", theme.skipped);
    let wallpaper = theme.wallpaper.as_ref().unwrap();
    assert_eq!(
        (wallpaper.fit, wallpaper.zoom, wallpaper.focus),
        (Fit::Custom, 1.75, (0.1234, 1.0))
    );
    let written = write(&theme);
    assert!(written.contains("fit = \"custom\"\n"));
    assert!(written.contains("zoom = 1.75\nx = 0.1234\ny = 1.0000\n"));
    assert_eq!(read(&written), theme);
    assert_eq!(write(&read(&written)), written);
    let plain = read(&text.replace("custom", "cover"));
    assert_eq!(read(&write(&plain)), plain);
    assert!(write(&plain).contains("zoom = 1.75"));
    assert!(
        !write(&read(&format!(
            "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\n"
        )))
        .contains("zoom")
    );
    let wild = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\nfit = \"custom\"\nzoom = 40\nx = -1\ny = \"top\"\n"
    ));
    let wallpaper = wild.wallpaper.as_ref().unwrap();
    assert_eq!((wallpaper.zoom, wallpaper.focus), (1.0, (0.5, 0.5)));
    assert_eq!(wild.skipped.len(), 3, "{:?}", wild.skipped);
}

#[test]
fn write_is_canonical() {
    let messy = "plumecord-theme = 1\n# my notes\nname = \"Tidy\"\nbase = \"dark\"\n\n[layout]\ngap = 6\n\n[chat]\nheader = \"#ABC\"\nbackground = \"#101010\"\n\n[palette]\nborder = \"#000\"\naccent = \"#5865F2ff\"\n\n[shape]\nradius = 1\n";
    assert_eq!(
        write(&read(messy)),
        "# Plumecord theme, format 1\nplumecord-theme = 1\nname = \"Tidy\"\nbase = \"dark\"\n\n[palette]\naccent = \"#5865f2\"\nborder = \"#000000\"\n\n[chat]\nbackground = \"#101010\"\nheader = \"#aabbcc\"\n\n[shape]\nradius = 1.00\n\n[layout]\ngap = 6\n"
    );
}

#[test]
fn oversized_file_is_refused_before_parsing() {
    let mut big = String::from("plumecord-theme = 1\n");
    big.push_str(&"# ".repeat(257 * 512));
    assert!(big.len() > MAX_TEXT);
    assert_eq!(parse(big.as_bytes()), Err(FormatError::TooLarge));
    let mut huge = String::from("plumecord-theme = 1\n[wallpaper]\ndata = \"");
    huge.push_str(&"A".repeat(17 << 20));
    huge.push_str("\"\n");
    assert_eq!(parse(huge.as_bytes()), Err(FormatError::TooLarge));
    let mut padded = String::from("plumecord-theme = 1\n[wallpaper]\ndata = \"AAAA\"\n");
    padded.push_str(&"#".repeat(MAX_TEXT));
    assert_eq!(parse(padded.as_bytes()), Err(FormatError::TooLarge));
}

#[test]
fn hostile_file_is_refused_before_parsing() {
    let mut hostile = String::from("plumecord-theme = 1\n# [wallpaper]\ndata = 1\nx = [1");
    while hostile.len() < 16 << 20 {
        hostile.push_str(",1");
    }
    hostile.push_str("]\n");
    let started = std::time::Instant::now();
    assert_eq!(parse(hostile.as_bytes()), Err(FormatError::TooLarge));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    for disguised in [
        "plumecord-theme = 1\n[other]\ndata = \"AAAA\"\n",
        "plumecord-theme = 1\nnote = \"\"\"\n[wallpaper]\ndata = \"AAAA\"\n\"\"\"\n",
        "plumecord-theme = 1\n[wallpaper.more]\ndata = \"AAAA\"\n",
    ] {
        let padded = format!("{disguised}{}", "#".repeat(MAX_TEXT));
        assert_eq!(
            parse(padded.as_bytes()),
            Err(FormatError::TooLarge),
            "{disguised}"
        );
    }
}

#[test]
fn embedded_wallpaper_is_split_out_before_parsing() {
    let image = "A".repeat(1 << 20);
    let text = format!(
        "\u{feff}plumecord-theme = 1\nname = \"Pic\"\n[wallpaper]\ndim = 0.3\n  data = \"{image}\"  \r\n[layout]\ngap = 4\n"
    );
    let theme = parse(text.as_bytes()).unwrap();
    let wallpaper = theme.wallpaper.unwrap();
    assert_eq!(wallpaper.data.map(|data| data.len()), Some(3 << 18));
    assert!((wallpaper.dim - 0.3).abs() < f32::EPSILON);
    assert_eq!(theme.layout.gap, Some(4));
    let twice = "plumecord-theme = 1\n[wallpaper]\ndata = \"AAAA\"\ndata = \"AAAA\"\n";
    assert!(parse(twice.as_bytes()).is_err());
    let late = "plumecord-theme = 1\n[wallpaper]\ndata = \"AAAA\"\n[wallpaper]\nfit = \"tile\"\n";
    assert!(matches!(
        parse(late.as_bytes()),
        Err(FormatError::Damaged { .. })
    ));
}

#[test]
fn deep_nesting_is_refused_without_parsing() {
    for text in [
        format!("plumecord-theme = 1\nx = {}", "[".repeat(10_000)),
        format!("plumecord-theme = 1\n{}", "[".repeat(10_000)),
        format!("plumecord-theme = 1\nx = {}", "{a = ".repeat(10_000)),
        format!("plumecord-theme = 1\n{} = 1", vec!["a"; 10_000].join(".")),
        format!("plumecord-theme = 1\n[{}]", vec!["a"; 10_000].join(".")),
        "plumecord-theme = 1\n[a.b.c.d]\ne.f.g.h.i = 1\n".to_owned(),
    ] {
        assert_eq!(parse(text.as_bytes()), Err(FormatError::TooDeep));
    }
    let fine = read(
        "plumecord-theme = 1\ndescription = \"[[[[[[[[[[{{{{{{{{{{\"\n[effects.accent-gradient]\nfrom = \"#fff\"\nto = \"#000\"\n",
    );
    assert!(fine.accent_gradient.is_some());
}

#[test]
fn newer_format_is_refused() {
    let error = parse(b"plumecord-theme = 2\nname = \"Next\"\n").unwrap_err();
    assert_eq!(error, FormatError::Newer(2));
    assert_eq!(
        error.to_string(),
        "This theme needs a newer Plumecord. Update Plumecord to use it"
    );
}

#[test]
fn missing_format_is_not_a_theme() {
    for text in [
        "name = \"Lost\"\n",
        "plumecord-theme = \"1\"\n",
        "plumecord-theme = 0\n",
    ] {
        assert_eq!(
            parse(text.as_bytes()),
            Err(FormatError::NotATheme),
            "{text}"
        );
    }
    assert_eq!(parse(b"\x89PNG\r\n\x1a\n\0\0"), Err(FormatError::NotText));
    assert_eq!(
        parse(b"plumecord-theme = 1\nname = \n"),
        Err(FormatError::Damaged { line: 2 })
    );
    assert_eq!(
        FormatError::NotATheme.to_string(),
        "This is not a Plumecord theme file"
    );
    assert_eq!(FormatError::NotText.to_string(), "This is not a theme file");
    assert_eq!(
        FormatError::Damaged { line: 7 }.to_string(),
        "The theme file is damaged near line 7"
    );
    assert_eq!(
        FormatError::TooLarge.to_string(),
        "The theme file is too large"
    );
    assert_eq!(
        FormatError::TooDeep.to_string(),
        "The theme file is nested too deeply"
    );
}

#[test]
fn vencord_css_is_recognised() {
    for css in [
        ":root { --x: #fff }\n",
        "/**\n * @name Midnight\n */\n.theme-dark { --background: #000; }\n",
        "@import url(\"https://example.com/theme.css\");\n",
        "\n\n  .theme-dark {\n  --a: #000;\n}\n",
        "#app-mount { color: red; }\n",
    ] {
        assert_eq!(parse(css.as_bytes()), Err(FormatError::Vencord), "{css}");
    }
    assert_eq!(
        FormatError::Vencord.to_string(),
        "This is a Vencord theme. Plumecord can't use Vencord themes, pick a Plumecord theme"
    );
    let theme = read("plumecord-theme = 1\ndescription = \"a {b: c} theme\"\n");
    assert_eq!(theme.description.as_deref(), Some("a {b: c} theme"));
    let multiline = read("plumecord-theme = 1\ndescription = \"\"\"\n.x { color: red }\n\"\"\"\n");
    assert!(multiline.description.is_some());
}

#[test]
fn bad_values_are_skipped_and_listed() {
    let theme = read(
        "plumecord-theme = 1\nbase = \"sepia\"\n[palette]\naccent = \"#ggg\"\ntext = \"red\"\n[shape]\nradius = 9\n[type]\nsize = 300\n[wallpaper]\nfit = \"stretch\"\nimage = \"not-a-sha\"\n[layout]\ngap = 99\npanels = 3\n",
    );
    for path in [
        "base",
        "palette.accent",
        "palette.text",
        "shape.radius",
        "type.size",
        "wallpaper.fit",
        "wallpaper.image",
        "layout.gap",
        "layout.panels",
    ] {
        assert!(
            theme.skipped.iter().any(|p| p == path),
            "{path}: {:?}",
            theme.skipped
        );
    }
    assert_eq!(theme.skipped.len(), 9);
    assert!(theme.colors.is_empty() && theme.radius.is_none() && theme.size.is_none());
    assert_eq!(theme.layout.gap, None);
    let wallpaper = theme.wallpaper.unwrap();
    assert_eq!(wallpaper.image, None);
    assert_eq!(theme.unknown, Vec::<String>::new());
}

#[test]
fn unknown_keys_survive_a_round_trip() {
    let theme = read(
        "plumecord-theme = 1\nmood = \"calm\"\n[chat]\nglow = \"#fff\"\nbackground = \"#101010\"\n[future]\nx = 1\n[future.deep]\ny = [1, 2]\n[shape.corners]\ntail = 3\n[layout.header]\nshadow = true\n[tokens]\nnew-token = \"#123456\"\n",
    );
    assert_eq!(
        theme.unknown,
        [
            "chat.glow",
            "future",
            "layout.header.shadow",
            "mood",
            "shape.corners.tail",
            "tokens.new-token"
        ]
    );
    let written = write(&theme);
    assert!(
        written.contains("[chat]\nbackground = \"#101010\"\nglow = \"#fff\"\n"),
        "{written}"
    );
    let again = read(&written);
    assert_eq!(again, theme);
    assert_eq!(
        again.kept["future"]["deep"]["y"].as_array().unwrap().len(),
        2
    );
}

#[test]
fn hide_list_is_capped() {
    let names = vec!["\"channel-topic\""; 10_000].join(", ");
    let theme = read(&format!(
        "plumecord-theme = 1\n[layout]\nhide = [{names}]\n"
    ));
    assert_eq!(theme.layout.hide, ["channel-topic"]);
    assert_eq!(theme.skipped, ["layout.hide"]);
    let names = (0..10_000)
        .map(|i| format!("\"piece-{i}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let theme = read(&format!(
        "plumecord-theme = 1\n[layout]\nhide = [{names}]\n"
    ));
    assert_eq!(
        theme.kept["layout"]["hide"].as_array().unwrap().len(),
        MAX_HIDE
    );
    assert!(theme.unknown.len() <= 64);
}

#[test]
fn unknown_hide_names_are_listed() {
    let theme = read(
        "plumecord-theme = 1\n[layout]\nhide = [\"composer-gift\", \"titlebar-inbox\", 4, \"composer-gift\"]\n",
    );
    assert_eq!(theme.layout.hide, ["composer-gift"]);
    assert_eq!(theme.unknown, ["layout.hide.titlebar-inbox"]);
    assert_eq!(theme.skipped, ["layout.hide"]);
    let written = write(&theme);
    assert!(
        written.contains("hide = [\"composer-gift\", \"titlebar-inbox\"]"),
        "{written}"
    );
    assert_eq!(read(&written).layout.hide, ["composer-gift"]);
}

#[test]
fn look_wins_in_a_merge() {
    let theme = read(
        "plumecord-theme = 1\nname = \"Base\"\nbase = \"darker\"\n[palette]\naccent = \"#111111\"\nbackground = \"#222222\"\n[shape]\nradius = 0.5\n[layout]\npanels = \"floating\"\nhide = [\"channel-topic\"]\n",
    );
    let look = read(
        "plumecord-theme = 1\n[palette]\naccent = \"#ff0000\"\n[shape]\nradius = 2\n[type]\nfont = \"Inter\"\n[layout]\nhide = [\"titlebar-help\"]\n",
    );
    let merged = merge(&theme, &look);
    assert_eq!(merged.name, "Base");
    assert_eq!(merged.base, Some(Base::Darker));
    assert_eq!(merged.colors["palette.accent"], Color::rgb(255, 0, 0));
    assert_eq!(
        merged.colors["palette.background"],
        Color::rgb(0x22, 0x22, 0x22)
    );
    assert_eq!(merged.radius, Some(2.0));
    assert_eq!(merged.font.as_deref(), Some("Inter"));
    assert_eq!(merged.layout.panels, Some(Panels::Floating));
    assert_eq!(merged.layout.hide, ["channel-topic", "titlebar-help"]);
}

#[test]
fn strings_are_cleaned_and_capped() {
    let long = "x".repeat(400);
    let theme = read(&format!(
        "plumecord-theme = 1\nname = \"  Evil\\u202e Name\\n*/}}  \"\nauthor = \"{long}\"\ndescription = \"{long}\"\n"
    ));
    assert_eq!(theme.name, "Evil Name*/}");
    assert_eq!(theme.author.as_ref().unwrap().chars().count(), 64);
    assert_eq!(theme.description.as_ref().unwrap().chars().count(), 280);
    assert_eq!(
        read("plumecord-theme = 1\nname = \"\\u200b \"\n").name,
        "Untitled theme"
    );
    assert_eq!(text::shown(" a\u{202e}b "), "ab");
    assert_eq!(text::capped("abcdef", 3), "abc");
    assert_eq!(text::capped("ab  cd", 3), "ab");
}

#[test]
fn fonts_must_be_plain() {
    assert_eq!(
        text::plain(" JetBrains Mono "),
        Some("JetBrains Mono".to_owned())
    );
    assert_eq!(text::plain("Fira_Code-2"), Some("Fira_Code-2".to_owned()));
    for bad in [
        "",
        "x\"); } * { color: red",
        "a;b",
        "url(x)",
        "Ünïcode",
        &"a".repeat(65),
    ] {
        assert_eq!(text::plain(bad), None, "{bad}");
    }
    let theme = read(
        "plumecord-theme = 1\n[type]\nfont = \"x\\\"); } * { color: red\"\ncode-font = \"Iosevka\"\n",
    );
    assert_eq!(theme.font, None);
    assert_eq!(theme.code_font.as_deref(), Some("Iosevka"));
    assert_eq!(theme.skipped, ["type.font"]);
}

#[test]
fn wallpaper_data_is_decoded_and_never_written_by_write() {
    let theme = read(
        "plumecord-theme = 1\nname = \"Pic\"\n[wallpaper]\ndata = \"iVBORw0KGgo=\"\ndim = 0.3\n[layout]\ngap = 4\n",
    );
    let wallpaper = theme.wallpaper.as_ref().unwrap();
    assert_eq!(wallpaper.data.as_deref(), Some(&b"\x89PNG\r\n\x1a\n"[..]));
    let written = write(&theme);
    assert!(!written.contains("data"), "{written}");
    let shared = write_shared(&theme, Some(b"\x89PNG\r\n\x1a\n"));
    assert!(
        shared.trim_end().ends_with("data = \"iVBORw0KGgo=\""),
        "{shared}"
    );
    assert!(shared.find("[layout]") < shared.find("[wallpaper]"));
    assert_eq!(read(&shared).wallpaper, theme.wallpaper);
    let broken = read("plumecord-theme = 1\n[wallpaper]\ndata = \"!!not base64\"\n");
    assert_eq!(broken.wallpaper.unwrap().data, None);
    assert_eq!(broken.skipped, ["wallpaper.data"]);
}

#[test]
fn token_table_is_capped() {
    let mut text = String::from("plumecord-theme = 1\n[tokens]\n");
    for name in tokens::TOKENS {
        let _ = writeln!(text, "{name} = \"#010203\"");
    }
    for index in 0..2000 {
        let _ = writeln!(text, "zz-made-up-{index:04} = \"#010203\"");
    }
    let theme = read(&text);
    assert_eq!(theme.tokens.len(), tokens::TOKENS.len());
    let kept = theme.kept["tokens"].as_table().unwrap().len();
    assert_eq!(kept + theme.tokens.len(), MAX_TOKENS);
    assert_eq!(
        theme.skipped.len(),
        tokens::TOKENS.len() + 2000 - MAX_TOKENS
    );
    assert!(theme.unknown.len() <= 64);
}

fn mutate(text: &str, edits: &[(usize, u8, u8)]) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    for &(at, byte, kind) in edits {
        if bytes.is_empty() {
            break;
        }
        let at = at % bytes.len();
        match kind % 3 {
            0 => bytes[at] = byte,
            1 => bytes.insert(at, byte),
            _ => {
                bytes.remove(at);
            }
        }
    }
    bytes
}

fn holds(bytes: &[u8]) {
    if let Ok(theme) = parse(bytes) {
        let written = write(&theme);
        let again = parse(written.as_bytes()).expect("written theme reads back");
        assert_eq!(write(&again), written);
        let shared = write_shared(&theme, Some(b"x"));
        parse(shared.as_bytes()).expect("shared theme reads back");
    }
}

proptest! {
    #[test]
    fn parser_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        holds(&bytes);
    }

    #[test]
    fn mutated_themes_never_panic(edits in proptest::collection::vec((any::<usize>(), any::<u8>(), any::<u8>()), 1..12)) {
        holds(&mutate(&full(), &edits));
        holds(&mutate("plumecord-theme = 1\n[a]\nb = {c = [1, {d = \"\"\"x\"\"\"}]}\n'k.e' = 'v'\n", &edits));
    }
}
