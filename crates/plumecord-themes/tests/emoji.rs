use plumecord_themes::emoji::{
    CATEGORIES, HOST, MAX_IMAGE, MAX_SIDE, category, image_url, is_png, name, set, svg,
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
        assert!(plumecord_themes::imports::allowed(&url).is_ok(), "{url}");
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
