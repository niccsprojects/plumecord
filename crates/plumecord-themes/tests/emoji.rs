use plumecord_themes::emoji::{
    CATEGORIES, HOST, MAX_IMAGE, MAX_SIDE, SETS, category, image_url, is_png, name, set,
    set_in_css, set_in_link, svg,
};
use plumecord_themes::emoji_names::{NAMES, STEMS};

#[test]
fn urls_are_built_only_from_known_parts() {
    assert_eq!(
        image_url("Apple", "grinning").as_deref(),
        Some(
            "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/emojis/Apple/people/grinning.png"
        )
    );
    assert_eq!(
        image_url("Microsoft-3D", "flag_us").as_deref(),
        Some(
            "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/emojis/Microsoft-3D/flags/flag_us.png"
        )
    );
    for (set, name) in [
        ("Nokia", "grinning"),
        ("apple", "grinning"),
        ("../Apple", "grinning"),
        ("Apple", "no_such_emoji"),
        ("Apple", "../x"),
        ("Apple", "a/b"),
        ("Apple", ""),
        ("Apple", "grinning.png"),
        ("Apple", "Grinning"),
    ] {
        assert_eq!(image_url(set, name), None, "{set} {name}");
    }
    for &(name, _) in NAMES {
        let url = image_url("Apple", name).expect(name);
        assert!(url.starts_with(&format!("https://{HOST}/")), "{url}");
        assert!(plumecord_themes::link::allowed(&url).is_ok(), "{url}");
    }
}

#[test]
fn tones_find_their_category() {
    assert_eq!(category("thumbsup_tone3"), Some("people"));
    assert_eq!(category("handshake_tone1_tone2"), None);
    assert_eq!(category("dog"), Some("nature"));
    assert_eq!(category("thumbsup_tone9"), None);
}

#[test]
fn names_are_sorted_and_unique() {
    assert!(NAMES.len() > 3000);
    assert!(NAMES.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert!(STEMS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert!(
        NAMES
            .iter()
            .all(|&(_, category)| CATEGORIES.contains(&category))
    );
    assert!(STEMS.iter().all(|&(_, name)| category(name).is_some()));
}

#[test]
fn stems_map_to_the_sets_names() {
    for (stem, expected) in [
        ("1f600", "grinning"),
        ("1f44d", "thumbsup"),
        ("1f44d-1f3fd", "thumbsup_tone3"),
        ("1f44b-1f3fb", "wave_tone1"),
        ("1f91d", "handshake"),
        ("1f1fa-1f1f8", "flag_us"),
        ("2764", "heart"),
        ("1f436", "dog"),
    ] {
        assert_eq!(name(stem), Some(expected), "{stem}");
    }
    for stem in [
        "",
        "zz",
        "1F600",
        "1f600.svg",
        "emoji/1f600",
        "1faea",
        "1f91d-1f3fb",
        "1faf1-1f3fb-200d-1faf2-1f3fc",
    ] {
        assert_eq!(name(stem), None, "{stem}");
    }
}

#[test]
fn only_png_is_kept() {
    let sized = |width: u32, height: u32| {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png
    };
    assert!(is_png(&sized(160, 160)));
    assert!(is_png(&sized(1, 72)));
    for (width, height) in [
        (161, 160),
        (160, 161),
        (0, 160),
        (160, 0),
        (8000, 8000),
        (u32::MAX, 1),
    ] {
        assert!(!is_png(&sized(width, height)), "{width}x{height}");
    }
    assert!(!is_png(&sized(160, 160)[..23]));
    assert!(!is_png(
        b"\x89PNG\r\n\x1a\n\0\0\0\rIDAT\0\0\0\x10\0\0\0\x10"
    ));
    assert!(!is_png(
        b"\x89PNG\r\n\x1a\n\0\0\0\x0eIHDR\0\0\0\x10\0\0\0\x10"
    ));
    assert!(!is_png(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"));
    assert!(!is_png(b"<!doctype html>"));
    assert!(!is_png(b"<svg onload=\"x\">"));
    assert!(!is_png(b"\x89PNG"));
    assert!(!is_png(b""));
    assert_eq!(MAX_SIDE, 160);
    assert_eq!(MAX_IMAGE, 256 * 1024);
}

#[test]
fn a_png_is_wrapped_as_an_svg_image() {
    let wrapped = svg(b"\x89PNG\r\n\x1a\n");
    assert!(wrapped.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(wrapped.contains("xlink:href=\"data:image/png;base64,iVBORw0KGgo=\""));
    assert!(wrapped.ends_with("</svg>"));
    assert!(svg(b"ab").contains("base64,YWI=\""));
    assert!(svg(b"abc").contains("base64,YWJj\""));
    assert!(svg(b"a").contains("base64,YQ==\""));
}

#[test]
fn emoji_replace_is_recognised() {
    let owner = "/**\n * @name Late Shift\n * @author mira\n * @version 2.1.0\n */\n\n\
        /*\n\tother set, off\n\
        \t@import url(https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/Google.css);\n*/\n\n\
        /* picked set */\n\
        @import url(https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/Apple.css);\n\
        /* end */";
    assert_eq!(set_in_css(owner), Some("Apple"));
    let base = "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/";
    assert_eq!(
        set_in_css(&format!("@import url('{base}Microsoft-3D.css');")),
        Some("Microsoft-3D")
    );
    for set in SETS {
        assert_eq!(
            set_in_css(&format!("@import \"{base}{set}.css\";")),
            Some(set)
        );
    }
    for css in [
        format!("@import url({base}apple.css);"),
        format!("@import url({base}Twemoji.css);"),
        format!("@import url({base}Apple.css.css);"),
        format!("/* @import url({base}Apple.css); */"),
        format!("a {{ @import url({base}Apple.css); }}"),
        "@import url(http://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/Apple.css);"
            .to_owned(),
        String::new(),
    ] {
        assert_eq!(set_in_css(&css), None, "{css}");
    }
}

#[test]
fn emoji_replace_links_are_recognised() {
    let base = "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/";
    assert_eq!(
        set_in_link(&format!(" {base}Samsung-Old.css ")),
        Some("Samsung-Old")
    );
    for link in [
        format!("{base}apple.css"),
        format!("{base}Apple.css?x=1"),
        format!("{base}Apple"),
        "https://example.com/Apple.css".to_owned(),
        format!("@dark {base}Apple.css"),
    ] {
        assert_eq!(set_in_link(&link), None, "{link}");
    }
}

#[test]
fn codes_and_pasted_emoji_come_out_as_discord_spells_them() {
    use plumecord_themes::emoji::{leading, named};
    assert_eq!(named("skull").as_deref(), Some("\u{1f480}"));
    assert_eq!(named("heart").as_deref(), Some("\u{2764}\u{fe0f}"));
    assert_eq!(named("one").as_deref(), Some("1\u{fe0f}\u{20e3}"));
    assert_eq!(named("+1"), named("thumbsup"));
    assert_eq!(named("no such emoji"), None);

    let heart = "\u{2764}\u{fe0f}";
    assert_eq!(leading("\u{2764}"), Some((heart.to_owned(), 3)));
    assert_eq!(
        leading("\u{2764}\u{fe0f}\u{1f525}"),
        Some((heart.to_owned(), 6))
    );
    let coder = "\u{1f469}\u{1f3fd}\u{200d}\u{1f4bb}";
    assert_eq!(
        leading(&format!("{coder}!")),
        Some((coder.to_owned(), coder.len()))
    );
    let flags = "\u{1f1e9}\u{1f1ea}\u{1f1eb}\u{1f1f7}";
    assert_eq!(leading(flags), Some((flags[..8].to_owned(), 8)));
    assert_eq!(leading("1 cat"), None);
    assert_eq!(leading(""), None);
}

#[test]
fn every_code_has_an_emoji() {
    use plumecord_themes::emoji::named;
    use plumecord_themes::emoji_codes::{CODES, MARKED};
    assert!(CODES.len() > 3900 && MARKED.len() > 100);
    assert!(CODES.is_sorted_by(|a, b| a.0 < b.0) && MARKED.is_sorted());
    assert!(CODES.iter().all(|(code, _)| named(code).is_some()));
}
