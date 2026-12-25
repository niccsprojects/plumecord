use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use phoenix_themes::ThemeSpec;
use plumecord_themes::compile::{
    COMPILER, Caps, GRADIENT_HOST, Painted, background_gradient, compile, header, painted, shown,
};
use plumecord_themes::derive::{
    Tones, darker, hard_over_picture, low_contrast, over_picture as lifted, resolve, starting_tint,
};
use plumecord_themes::mapping::{SLOTS, Support, slot};
use plumecord_themes::slots::{COLORS, CORNERS, HIDEABLE};
use plumecord_themes::text::plain;
use plumecord_themes::theme::{Area, FORMAT, Fit, Theme, merge, parse};
use plumecord_themes::tint::is_neutral;
use plumecord_themes::{Color, ThemeMode, is_token, tokens};

const SHA: &str = "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12";

const fn none(_: &str) -> Option<String> {
    None
}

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

fn resolved(css: &str, mode: ThemeMode) -> BTreeMap<String, Color> {
    ThemeSpec::parse_css(css).resolve(mode).tokens
}

fn at(table: &[u32; tokens::TOKENS.len()], name: &str) -> Color {
    Color::from_rgba_u32(table[tokens::TOKENS.binary_search(&name).unwrap()])
}

fn element_rules(css: &str) -> Vec<&str> {
    css.lines()
        .filter(|line| line.starts_with('#') && line.contains('{'))
        .collect()
}

fn schema_keys() -> Vec<String> {
    let mut keys: Vec<String> = COLORS.iter().map(|key| (*key).to_owned()).collect();
    keys.push("shape.radius".to_owned());
    keys.extend(CORNERS.iter().map(|name| format!("shape.corners.{name}")));
    for key in [
        "type.font",
        "type.code-font",
        "type.size",
        "density.messages",
        "density.lists",
        "wallpaper.image",
        "wallpaper.data",
        "wallpaper.area",
        "wallpaper.fit",
        "wallpaper.dim",
        "wallpaper.blur",
        "wallpaper.surfaces",
        "effects.accent-gradient",
        "effects.background-gradient",
        "layout.panels",
        "layout.gap",
        "layout.server-list",
        "layout.member-list",
        "layout.channel-list-width",
        "layout.member-list-width",
        "layout.chat-max-width",
        "layout.messages",
        "layout.header.height",
        "layout.composer.floating",
    ] {
        keys.push(key.to_owned());
    }
    keys.extend(HIDEABLE.iter().map(|name| format!("layout.hide.{name}")));
    keys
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
fn every_schema_key_has_a_slot() {
    let keys = schema_keys();
    for key in &keys {
        assert!(slot(key).is_some(), "{key}");
    }
    for (index, slot) in SLOTS.iter().enumerate() {
        assert!(keys.iter().any(|key| key == slot.key), "{}", slot.key);
        assert!(
            SLOTS[..index].iter().all(|other| other.key != slot.key),
            "{} twice",
            slot.key
        );
        for name in slot.tokens {
            assert!(is_token(name), "{} names {name}", slot.key);
        }
        for (selector, property) in slot.rules {
            assert!(selector.starts_with('#') && !property.is_empty());
        }
        if let Support::No(_) = slot.support {
            assert!(
                slot.tokens.is_empty() && slot.rules.is_empty(),
                "{}",
                slot.key
            );
        }
    }
}

#[test]
fn palette_only_theme_sets_every_token() {
    let theme = fixture("palette-only");
    let css = compile(&theme, SHA, &none);
    let dark = resolved(&css, ThemeMode::Dark);
    let table = resolve(&theme);
    for (name, packed) in tokens::TOKENS.iter().zip(&table) {
        assert!(css.contains(&format!("  --{name}: ")), "{name}");
        assert_eq!(
            dark.get(*name),
            Some(&Color::from_rgba_u32(*packed)),
            "{name}"
        );
    }
    assert_eq!(
        at(&table, "background-brand"),
        theme.colors["palette.accent"]
    );
    assert_eq!(at(&table, "text-default"), theme.colors["palette.text"]);
    assert_eq!(
        at(&table, "chat-background-default"),
        theme.colors["palette.background"]
    );
    assert_eq!(
        at(&table, "background-surface-high"),
        theme.colors["palette.surface"]
    );
    assert_eq!(element_rules(&css), Vec::<&str>::new());
}

#[test]
fn background_keeps_the_grey_steps() {
    let theme = read("plumecord-theme = 1\n[palette]\nbackground = \"#20304a\"\n");
    let table = resolve(&theme);
    let pick = Color::rgb(0x20, 0x30, 0x4a).to_hsla();
    let anchor = at(&tokens::DARK, "chat-background-default").to_hsla().l;
    let mut tinted = 0;
    for (index, packed) in tokens::DARK.iter().enumerate() {
        let default = Color::from_rgba_u32(*packed);
        let out = Color::from_rgba_u32(table[index]);
        if !is_neutral(default) {
            assert_eq!(out, default, "{}", tokens::TOKENS[index]);
            continue;
        }
        tinted += 1;
        let step = default.to_hsla().l - anchor;
        let expected = (pick.l + step).clamp(0.0, 1.0);
        assert!(
            (out.to_hsla().l - expected).abs() < 0.01,
            "{}",
            tokens::TOKENS[index]
        );
        assert_eq!(out.a, default.a);
    }
    assert!(tinted > 20);
    let lower = at(&table, "background-base-lower").to_hsla().l;
    let low = at(&table, "background-base-low").to_hsla().l;
    assert!(lower < low);
}

#[test]
fn named_slot_beats_palette_and_tokens_beat_both() {
    let theme = read(
        "plumecord-theme = 1\n[palette]\ntext = \"#aaaaaa\"\n[text]\nnormal = \"#bbbbbb\"\n[tokens]\ntext-default = \"#cccccc\"\n",
    );
    let table = resolve(&theme);
    assert_eq!(at(&table, "text-default"), Color::rgb(0xcc, 0xcc, 0xcc));
    assert_eq!(
        at(&table, "interactive-text-default"),
        Color::rgb(0xbb, 0xbb, 0xbb)
    );
    assert_eq!(at(&table, "icon-default"), Color::rgb(0xaa, 0xaa, 0xaa));
}

#[test]
fn derived_steps_are_as_pinned() {
    let theme = read(
        "plumecord-theme = 1\n[palette]\nbackground = \"#101418\"\ntext = \"#e0e4ea\"\naccent = \"#2f81f7\"\nborder = \"#ffffff20\"\n",
    );
    let table = resolve(&theme);
    let text = Color::rgb(0xe0, 0xe4, 0xea);
    let background = at(&table, "chat-background-default");
    assert_eq!(background, Color::rgb(0x10, 0x14, 0x18));
    assert_eq!(at(&table, "text-muted"), text.mix(background, 0.4));
    assert_eq!(at(&table, "text-strong"), text.mix(Color::WHITE, 0.3));
    let accent = Color::rgb(0x2f, 0x81, 0xf7);
    assert_eq!(
        at(&table, "control-primary-background-hover"),
        darker(accent, 0.08)
    );
    assert_eq!(
        at(&table, "control-primary-background-active"),
        darker(accent, 0.16)
    );
    assert_eq!(at(&table, "mention-background"), accent.with_alpha(0x3d));
    assert_eq!(
        at(&table, "message-highlight-background-hover"),
        accent.with_alpha(0x1f)
    );
    let lightness = |color: Color| plumecord_themes::derive::oklab(color)[0];
    assert!((lightness(accent) - lightness(darker(accent, 0.08)) - 0.08).abs() < 0.01);
    assert_eq!(
        at(&table, "control-primary-text-default"),
        Color::rgb(0, 0, 0)
    );
    let deep = read("plumecord-theme = 1\n[palette]\naccent = \"#1f3a8a\"\n");
    assert_eq!(
        at(&resolve(&deep), "control-primary-text-default"),
        Color::WHITE
    );
    let yellow = read("plumecord-theme = 1\n[palette]\naccent = \"#ffe14d\"\n");
    assert_eq!(
        at(&resolve(&yellow), "control-primary-text-default"),
        Color::rgb(0, 0, 0)
    );
    assert_eq!(
        at(&table, "border-subtle"),
        Color::rgba(255, 255, 255, 0x20)
    );
    assert_eq!(
        at(&table, "border-strong"),
        Color::rgba(255, 255, 255, 0x40)
    );
    let light = read("plumecord-theme = 1\nbase = \"light\"\n[palette]\ntext = \"#303030\"\n");
    let dark_text = Color::rgb(0x30, 0x30, 0x30);
    assert_eq!(
        at(&resolve(&light), "text-strong"),
        dark_text.mix(Color::rgb(0, 0, 0), 0.3)
    );
}

#[test]
fn base_tables_are_used() {
    for (base, table) in [
        ("dark", &tokens::DARK),
        ("darker", &tokens::DARKER),
        ("midnight", &tokens::MIDNIGHT),
        ("light", &tokens::LIGHT),
    ] {
        let theme = read(&format!("plumecord-theme = 1\nbase = \"{base}\"\n"));
        assert_eq!(&resolve(&theme), table, "{base}");
    }
    assert_eq!(resolve(&read("plumecord-theme = 1\n")), tokens::DARK);
}

#[test]
fn wallpaper_leaves_page_tokens_solid_and_thins_what_sits_on_them() {
    let make = |area: &str| {
        read(&format!(
            "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\narea = \"{area}\"\nsurfaces = 0.6\n"
        ))
    };
    let chat = resolved(&compile(&make("chat"), SHA, &none), ThemeMode::Dark);
    let window = resolved(&compile(&make("window"), SHA, &none), ThemeMode::Dark);
    for tokens in [&chat, &window] {
        assert_eq!(tokens["embed-background"].a, 153);
        assert_eq!(tokens["chat-background-default"].a, 255);
        assert_eq!(tokens["background-base-lower"].a, 255);
        assert_eq!(tokens["background-base-lowest"].a, 255);
    }
    assert_eq!(chat["card-background-default"].a, 255);
    assert_eq!(window["card-background-default"].a, 153);
    let floating = |area: &str| {
        let mut theme = make(area);
        theme.layout.panels = Some(plumecord_themes::theme::Panels::Floating);
        compile(&theme, SHA, &none)
    };
    assert!(floating("chat").contains("#chat-pane { margin-block: 8px; margin-inline-start: 8px; border-radius: 8px; overflow: hidden; background: #393a41; }"));
    assert!(floating("window").contains("background: #393a4199; }"));
    assert!(!floating("window").contains("#app-body { background"));
    let css = compile(&make("window"), SHA, &none);
    assert!(css.contains(&format!("--plumecord-wallpaper: \"{SHA}\";")));
    assert!(css.contains("--plumecord-wallpaper-area: window;"));
    let no_image = read("plumecord-theme = 1\n[wallpaper]\nsurfaces = 0.6\n");
    let plain = resolved(&compile(&no_image, SHA, &none), ThemeMode::Dark);
    assert_eq!(plain["chat-background-default"].a, 255);
}

fn fill(css: &str, selector: &str) -> Color {
    let line = css
        .lines()
        .rfind(|line| line.starts_with(&format!("{selector} {{")) && line.contains("background: #"))
        .unwrap_or_else(|| panic!("no background on {selector}"));
    let hex = line
        .split("background: #")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .unwrap_or_default();
    let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
    let alpha = if hex.len() == 8 { byte(6) } else { 255 };
    Color::rgb(byte(0), byte(2), byte(4)).with_alpha(alpha)
}

const LOOK: &str = "plumecord-theme = 1\n[palette]\naccent = \"#1abc9c\"\n[wallpaper]\nimage = \"ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12\"\narea = \"window\"\nfit = \"cover\"\nsurfaces = 0.60\n";

fn wallpapered(more: &str, area: &str) -> String {
    let theme = read(&format!(
        "plumecord-theme = 1\n{more}\n[wallpaper]\nimage = \"{SHA}\"\narea = \"{area}\"\nsurfaces = 0.5\n"
    ));
    compile(&theme, SHA, &none)
}

fn behind(css: &str) -> Painted {
    let spec = ThemeSpec::parse_css(css);
    let problems = spec.elements().problems;
    assert!(problems.is_empty(), "{problems:?}");
    painted(&spec.root).expect("a wallpaper")
}

#[test]
fn a_wallpaper_carries_one_tint_and_the_page_colors() {
    let plain = resolve(&read("plumecord-theme = 1\n"));
    let chat = at(&plain, "chat-background-default");
    for area in ["chat", "window"] {
        for layout in ["", "[layout]\npanels = \"floating\""] {
            let css = wallpapered(layout, area);
            let painted = behind(&css);
            assert_eq!(painted.tint, chat.with_alpha(128), "{area} {layout}");
            assert_eq!(
                painted.panes,
                area == "window" && !layout.is_empty(),
                "{area} {layout}"
            );
            for page in [
                "background-base-lowest",
                "background-base-lower",
                "background-base-low",
                "chat-background-default",
                "app-frame-background",
                "tab-bar-background",
            ] {
                assert!(painted.pages.contains(&at(&plain, page)), "{page}");
            }
            for popout in [
                "background-surface-high",
                "background-surface-higher",
                "background-surface-highest",
                "modal-background",
            ] {
                assert!(painted.popouts.contains(&at(&plain, popout)), "{popout}");
            }
        }
    }
}

#[test]
fn a_wallpaper_leaves_settings_popouts_and_pages_solid() {
    for area in ["chat", "window"] {
        let css = wallpapered("", area);
        let tokens = resolved(&css, ThemeMode::Dark);
        let plain = resolve(&read("plumecord-theme = 1\n"));
        for solid in [
            "background-base-lowest",
            "background-base-lower",
            "background-base-low",
            "chat-background-default",
            "background-surface-high",
            "background-surface-higher",
            "background-surface-highest",
            "modal-background",
        ] {
            assert_eq!(tokens[solid], at(&plain, solid), "{solid} {area}");
        }
        assert!(!css.contains("#us-content {"));
        assert!(!css.contains("#rail {"));
        assert!(!css.contains("#chat-pane {"));
    }
    let card = at(
        &resolve(&read("plumecord-theme = 1\n")),
        "background-surface-high",
    );
    assert_eq!(
        fill(&wallpapered("", "window"), "#user-panels-card"),
        card.with_alpha(128)
    );
    assert!(!wallpapered("", "chat").contains("#user-panels-card {"));
}

#[test]
fn floating_panels_each_carry_the_tint() {
    let css = wallpapered("[layout]\npanels = \"floating\"", "window");
    let tint = behind(&css).tint;
    for panel in [
        "#rail",
        "#sidebar-nav",
        "#chat-pane",
        "#app-right-side-panel",
    ] {
        assert_eq!(fill(&css, panel), tint, "{panel}");
    }
    let css = wallpapered("[layout]\npanels = \"floating\"", "chat");
    assert_eq!(fill(&css, "#chat-pane").a, 255);
}

#[test]
fn a_themes_own_colors_stay_over_the_tint() {
    let themed = "[chat]\nheader = \"#102030\"\n[sidebar]\nheader = \"#203040\"\nuser-panel = \"#304050\"\n[member-list]\nbackground = \"#405060\"\n[settings]\nbackground = \"#506070\"";
    let css = wallpapered(themed, "window");
    for (surface, color) in [
        ("#channel-header", Color::rgb(0x10, 0x20, 0x30)),
        ("#guild-header-row", Color::rgb(0x20, 0x30, 0x40)),
        ("#user-panels-host", Color::rgb(0x30, 0x40, 0x50)),
    ] {
        assert_eq!(fill(&css, surface), color.with_alpha(128), "{surface}");
    }
    assert!(!css.contains("#user-panels-card {"));
    assert_eq!(fill(&css, "#us-content"), Color::rgb(0x50, 0x60, 0x70));
    assert!(behind(&css).pages.contains(&Color::rgb(0x40, 0x50, 0x60)));
    assert_eq!(
        fill(&wallpapered(themed, "chat"), "#channel-header"),
        Color::rgb(0x10, 0x20, 0x30)
    );
}

#[test]
fn built_in_themes_tell_popouts_from_pages() {
    let look = read(LOOK);
    for built in plumecord_themes::builtin::BUILT_IN {
        let theme = merge(&parse(built.toml.as_bytes()).unwrap(), &look);
        let painted = behind(&compile(&theme, SHA, &none));
        assert_eq!(painted.tint.a, 153, "{}", built.slug);
        assert!(
            painted.pages.contains(&painted.tint.with_alpha(255)),
            "{}",
            built.slug
        );
        assert!(
            painted
                .popouts
                .iter()
                .all(|popout| !painted.pages.contains(popout)),
            "{} {painted:?}",
            built.slug
        );
    }
}

#[test]
fn floating_panels_write_their_rules() {
    let theme = read(
        "plumecord-theme = 1\n[shape.corners]\npanels = 14\n[layout]\npanels = \"floating\"\ngap = 6\n",
    );
    let css = compile(&theme, SHA, &none);
    let rules = element_rules(&css);
    assert!(
        rules
            .iter()
            .any(|rule| rule.starts_with("#rail { background: #"))
    );
    for panel in ["#sidebar-nav", "#chat-pane", "#app-right-side-panel"] {
        let rule = rules
            .iter()
            .find(|rule| rule.starts_with(&format!("{panel} {{")))
            .unwrap();
        for part in [
            "margin-block: 6px;",
            "margin-inline-start: 6px;",
            "border-radius: 14px;",
            "overflow: hidden;",
            "background: #",
        ] {
            assert!(rule.contains(part), "{rule}");
        }
    }
    assert!(
        rules
            .iter()
            .any(|rule| rule.starts_with("#app-body { background: #")
                && rule.contains("padding-inline-end: 6px;"))
    );
    assert!(rules.contains(&"#user-panels-card { border-radius: 14px; }"));
    assert_eq!(
        element_rules(&compile(
            &read("plumecord-theme = 1\n[layout]\npanels = \"attached\"\ngap = 6\n"),
            SHA,
            &none
        )),
        Vec::<&str>::new()
    );
}

#[test]
fn hidden_pieces_write_display_none() {
    let names: Vec<String> = HIDEABLE.iter().map(|name| format!("\"{name}\"")).collect();
    let theme = read(&format!(
        "plumecord-theme = 1\n[layout]\nhide = [{}]\n",
        names.join(", ")
    ));
    let css = compile(&theme, SHA, &none);
    for selector in [
        "#channel-header-topic",
        "#gift-button-mount",
        "#help-link",
        "#user-panel-settings",
    ] {
        assert!(
            css.contains(&format!("{selector} {{ display: none; }}")),
            "{selector}"
        );
    }
    assert_eq!(element_rules(&css).len(), HIDEABLE.len());
}

#[test]
fn compiled_css_never_carries_theme_text() {
    let theme = fixture("hostile");
    let css = compile(&theme, SHA, &all);
    let (comment, rest) = css.split_once("*/").unwrap();
    assert!(comment.starts_with("/**\n"));
    assert!(!comment.contains('\u{202e}'));
    for line in comment
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
    {
        assert!(line.starts_with(" * @"), "{line}");
    }
    assert_eq!(
        comment
            .lines()
            .filter(|line| line.starts_with(" * @plumecord"))
            .count(),
        1
    );
    for bad in [
        "url(",
        "@import",
        "*/",
        "evil",
        "red;",
        "body",
        "!important",
    ] {
        assert!(!rest.contains(bad), "{bad} in\n{rest}");
    }
    for line in rest.lines() {
        let fine = line.starts_with("  --")
            || line == "}"
            || line == " */"
            || line.is_empty()
            || line.ends_with(" {")
            || (line.starts_with('#') && line.ends_with(" }") && line.matches('{').count() == 1)
            || line.starts_with("@font-face { font-family: \"gg sans");
        assert!(fine, "{line}");
    }
    for face in rest.lines().filter(|line| line.starts_with("@font-face")) {
        let family = face
            .split("local(\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert_eq!(plain(family).as_deref(), Some(family));
    }
}

#[test]
fn missing_capabilities_are_reported_not_dropped() {
    let theme = read(&format!(
        "plumecord-theme = 1\n[chat]\nheader = \"#202020\"\n[wallpaper]\nimage = \"{SHA}\"\narea = \"chat\"\n[effects.accent-gradient]\nfrom = \"#ff0000\"\nto = \"#00ff00\"\n[effects.background-gradient]\nfrom = \"#101010\"\nto = \"#303030\"\nangle = 45\n[type]\nfont = \"Figtree\"\n[layout]\npanels = \"floating\"\nserver-list = \"right\"\n"
    ));
    let caps = Caps {
        tokens: true,
        element_rules: false,
        fonts: false,
        gradients: false,
        wallpaper: false,
    };
    let report = shown(&theme, &caps, &all);
    assert_eq!(
        report.left_out,
        [
            "Chat header",
            "Font",
            "Wallpaper",
            "Accent gradient",
            "Background gradient",
            "Floating panels",
            "Server list side"
        ]
    );
    assert_eq!(
        report.lines(),
        [
            "Not shown on this Discord version: Chat header, Font, Wallpaper, Accent gradient, Background gradient, Floating panels, Server list side"
        ]
    );
    let css = compile(&theme, SHA, &all);
    for part in [
        "#channel-header { background: #202020; }",
        "#chat-pane {",
        "--plumecord-wallpaper:",
        "--plumecord-accent-gradient: #ff0000 #00ff00 180;",
        "--plumecord-background-gradient: #101010 #303030 45;",
        "#app-body { background: #101010; }",
        "#chat-pane::before { content: \"\"; position: absolute; inset: 0px; }",
        "src: local(\"Figtree\")",
    ] {
        assert!(css.contains(part), "{part}");
    }
    let fine = shown(&theme, &Caps::ALL, &none);
    assert_eq!(
        fine.lines(),
        [
            "Not shown on this Discord version: Accent gradient, Server list side",
            "Font Figtree is not installed"
        ]
    );
    assert!(!compile(&theme, SHA, &none).contains("@font-face"));
    let counted = shown(
        &read("plumecord-theme = 1\nfuture = 1\n[shape]\nradius = 7\n"),
        &Caps::ALL,
        &none,
    );
    assert_eq!(
        counted.lines(),
        [
            "Skipped 1 value that is not valid",
            "Kept but not used: 1 setting from a newer Plumecord"
        ]
    );
}

#[test]
fn background_gradient_reads_back_from_the_compiled_root() {
    let theme = read(
        "plumecord-theme = 1\n[effects.background-gradient]\nfrom = \"#10203040\"\nto = \"#ffffff\"\nangle = 270\n",
    );
    let css = compile(&theme, SHA, &all);
    assert!(css.contains(&format!("#{GRADIENT_HOST} {{ background: #10203040; }}")));
    let spec = ThemeSpec::parse_css(&css);
    let problems = spec.elements().problems;
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        background_gradient(&spec.root),
        Some((Color::rgba(0x10, 0x20, 0x30, 0x40), Color::WHITE, 270))
    );
    let mut root = spec.root;
    for bad in [
        "#fff #000 360",
        "#fff #000",
        "#fff red 90",
        "#fff #000 90 1",
    ] {
        root.insert("--plumecord-background-gradient".to_owned(), bad.to_owned());
        assert_eq!(background_gradient(&root), None, "{bad}");
    }
    let plain = compile(&read("plumecord-theme = 1\n"), SHA, &all);
    assert_eq!(
        background_gradient(&ThemeSpec::parse_css(&plain).root),
        None
    );
}

#[test]
fn wallpaper_reads_back_from_the_compiled_root() {
    let theme = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\narea = \"window\"\nfit = \"contain\"\ndim = 0.35\nblur = 12\n"
    ));
    let css = compile(&theme, SHA, &all);
    assert!(css.contains("#app-body::before { content: \"\"; position: absolute; inset: 0px; }"));
    let spec = ThemeSpec::parse_css(&css);
    let problems = spec.elements().problems;
    assert!(problems.is_empty(), "{problems:?}");
    let back = painted(&spec.root).unwrap();
    assert_eq!(
        back,
        Painted {
            sha: SHA.to_owned(),
            area: Area::Window,
            fit: Fit::Contain,
            dim: 0.35,
            blur: 12,
            animate: true,
            zoom: 1.0,
            focus: (0.5, 0.5),
            tint: Color::rgba(0x39, 0x3a, 0x41, 153),
            pages: back.pages.clone(),
            popouts: back.popouts.clone(),
            panes: false,
        }
    );
    let custom = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\nfit = \"custom\"\nzoom = 2.5\nx = 0.125\ny = 0.9\n"
    ));
    let css = compile(&custom, SHA, &all);
    assert!(css.contains("--plumecord-wallpaper-zoom: 2.50;"));
    assert!(css.contains("--plumecord-wallpaper-x: 0.1250;"));
    let framed = painted(&ThemeSpec::parse_css(&css).root).unwrap();
    assert_eq!(
        (framed.fit, framed.zoom, framed.focus),
        (Fit::Custom, 2.5, (0.125, 0.9))
    );
    let mut wild = ThemeSpec::parse_css(&css).root;
    wild.insert("--plumecord-wallpaper-zoom".to_owned(), "40".to_owned());
    wild.insert("--plumecord-wallpaper-x".to_owned(), "NaN".to_owned());
    let framed = painted(&wild).unwrap();
    assert_eq!((framed.zoom, framed.focus), (1.0, (0.5, 0.9)));
    assert!(!css.contains("-animate"));
    let still = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\nanimate = false\n"
    ));
    let css = compile(&still, SHA, &all);
    assert!(css.contains("--plumecord-wallpaper-animate: off"));
    assert!(painted(&ThemeSpec::parse_css(&css).root).is_some_and(|painted| !painted.animate));
    for (animate, plays, blur) in [("", true, 0), ("animate = false\n", false, 12)] {
        let video = read(&format!(
            "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\nvideo = true\nblur = 12\n{animate}"
        ));
        let css = compile(&video, SHA, &all);
        let root = ThemeSpec::parse_css(&css).root;
        assert_eq!(
            (
                plumecord_themes::compile::plays(&root),
                painted(&root).unwrap().blur
            ),
            (plays, blur)
        );
    }
    let mut root = spec.root;
    for (key, value) in [
        ("--plumecord-wallpaper", "\"ABC\""),
        ("--plumecord-wallpaper", "\"../../etc\""),
    ] {
        root.insert(key.to_owned(), value.to_owned());
        assert_eq!(painted(&root), None, "{value}");
    }
    let chat = compile(
        &read(&format!(
            "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\narea = \"chat\"\n"
        )),
        SHA,
        &all,
    );
    assert!(chat.contains("#chat-pane::before") && !chat.contains("#chat-pane { background"));
    let plain = compile(&read("plumecord-theme = 1\n"), SHA, &all);
    assert!(!plain.contains("::before"));
    assert_eq!(painted(&ThemeSpec::parse_css(&plain).root), None);
}

#[test]
fn look_over_theme_compiles_as_merge() {
    let theme = fixture("full");
    let look = read(
        "plumecord-theme = 1\n[palette]\naccent = \"#ff8800\"\n[layout]\nchat-max-width = 800\n",
    );
    let merged = merge(&theme, &look);
    let css = compile(&merged, SHA, &all);
    assert!(css.contains("--background-brand: #ff8800;"));
    assert!(css.contains("#chat-messages { max-width: 800px;"));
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

#[test]
fn header_reads_back() {
    let css = compile(&fixture("hostile"), SHA, &none);
    assert_eq!(header(&css), Some((FORMAT, COMPILER, SHA.to_owned())));
    assert_eq!(header(":root { --x: #fff; }"), None);
    let odd = compile(&fixture("palette-only"), "not hex! ", &none);
    assert_eq!(header(&odd), Some((FORMAT, COMPILER, "e".to_owned())));
}

#[test]
fn low_contrast_finds_grey_on_grey() {
    let grey =
        read("plumecord-theme = 1\n[palette]\nbackground = \"#666666\"\ntext = \"#777777\"\n");
    let found = low_contrast(&grey, None);
    assert!(
        found
            .iter()
            .any(|(front, back, ratio)| *front == "text.normal"
                && *back == "chat.background"
                && *ratio < 4.5),
        "{found:?}"
    );
    let crisp = read(
        "plumecord-theme = 1\n[palette]\nbackground = \"#000000\"\ntext = \"#ffffff\"\naccent = \"#2f81f7\"\n[member-list]\nbackground = \"#000000\"\n",
    );
    assert_eq!(low_contrast(&crisp, None), Vec::new());
}

const WHITE: Tones = Tones {
    dark: Color::WHITE,
    bright: Color::WHITE,
};

fn over_picture(slug: &str, more: &str) -> Theme {
    let base = plumecord_themes::builtin::built_in(slug).unwrap();
    let look = read(&format!(
        "plumecord-theme = 1\n[wallpaper]\nimage = \"{SHA}\"\n{more}"
    ));
    merge(&base, &look)
}

#[test]
fn the_contrast_hint_sees_the_picture() {
    let theme = over_picture("amoled", "surfaces = 0.6\n");
    assert_eq!(low_contrast(&theme, None), []);
    let low = low_contrast(&theme, Some(WHITE));
    let of = |front: &str, back: &str| {
        low.iter()
            .find(|(f, b, _)| (*f, *b) == (front, back))
            .map(|(.., ratio)| (ratio * 10.0).round() / 10.0)
    };
    assert_eq!(of("text.normal", "chat.background"), Some(4.0));
    assert_eq!(of("text.muted", "sidebar.background"), Some(1.8));
    assert_eq!(of("text.normal", "popouts.background"), None);
    let chat = over_picture("amoled", "area = \"chat\"\n");
    let low = low_contrast(&chat, Some(WHITE));
    assert!(low.iter().all(|(_, back, _)| *back == "chat.background"));
    assert!(hard_over_picture(&chat, WHITE));
    assert!(!hard_over_picture(
        &over_picture("amoled", "dim = 0.75\n"),
        WHITE
    ));
}

#[test]
fn small_text_is_lifted_just_enough_over_a_picture() {
    let grey = |level: u8| Color::rgb(level, level, level);
    for slug in ["amoled", "carbon", "nightfall"] {
        for bright in [Color::WHITE, grey(0xaa), grey(0x40)] {
            let tones = Tones {
                dark: grey(0x10),
                bright,
            };
            let mut theme = over_picture(slug, "");
            assert_eq!(lifted(&theme), theme, "nothing without its tones");
            let surfaces = starting_tint(&theme, tones);
            let wallpaper = theme.wallpaper.as_mut().unwrap();
            wallpaper.surfaces = surfaces;
            wallpaper.tones = Some(tones);
            let again = parse(plumecord_themes::theme::write(&theme).as_bytes()).unwrap();
            assert_eq!(again.wallpaper.unwrap().tones, Some(tones));
            let table = resolve(&lifted(&theme));
            let at = |name: &str| {
                Color::from_rgba_u32(table[tokens::TOKENS.binary_search(&name).unwrap()])
            };
            let panel = at("chat-background-default").with_alpha(255);
            for tone in [tones.dark, tones.bright] {
                let back = tone.mix(panel, surfaces);
                for name in ["text-muted", "text-link", "channels-default"] {
                    let ratio = at(name).contrast_ratio(back);
                    assert!(ratio >= 4.5, "{slug} {bright:?}: {name} is {ratio:.2}");
                }
            }
            let text = at("text-default").contrast_ratio(panel);
            assert!(at("text-muted").contrast_ratio(panel) < text, "{slug}");
        }
    }
}

#[test]
fn a_new_wallpaper_starts_readable_on_any_picture() {
    let grey = Color::rgb(0x80, 0x80, 0x80);
    let sky = Color::rgb(0x87, 0xce, 0xeb);
    let black = Color::rgb(0, 0, 0);
    for slug in ["amoled", "carbon", "nightfall"] {
        for tone in [Color::WHITE, sky, grey, black] {
            let tones = Tones {
                dark: tone,
                bright: tone,
            };
            let mut theme = over_picture(slug, "");
            let tint = starting_tint(&theme, tones);
            theme.wallpaper.as_mut().unwrap().surfaces = tint;
            assert_eq!(
                low_contrast(&theme, Some(tones)),
                [],
                "{slug} {tone:?} {tint}"
            );
            assert!((0.6..=0.95).contains(&tint));
            if tone == black {
                assert!((tint - 0.6).abs() < f32::EPSILON, "{slug}");
            }
        }
    }
    let light = read(&format!(
        "plumecord-theme = 1\nbase = \"light\"\n[wallpaper]\nimage = \"{SHA}\"\n"
    ));
    let mixed = Tones {
        dark: black,
        bright: Color::WHITE,
    };
    assert!(starting_tint(&light, mixed) > 0.7);
    let hopeless = read(&format!(
        "plumecord-theme = 1\n[text]\nnormal = \"#3a3a40\"\nmuted = \"#3a3a40\"\n[wallpaper]\nimage = \"{SHA}\"\n"
    ));
    assert!((starting_tint(&hopeless, WHITE) - 0.6).abs() < f32::EPSILON);
}
