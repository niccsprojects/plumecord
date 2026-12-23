#[path = "../../../modules/links-embeds/src/rules.rs"]
mod rules;

use rules::{APPS, CUSTOM, ENGINES, TIP_MAX, color_switches, engine_id, readable, tip};

#[test]
fn patterns_are_read_line_by_line() {
    let lines = "*.example.com #EB7396\n\n  a b   #00ff00 \nno color\nx #12345\ny #1234567\n#ffffff\n\
                 *.example.com #eb7396";
    assert_eq!(
        color_switches(lines),
        [
            "link-color-eb7396-*.example.com",
            "link-color-00ff00-a b",
            "link-color-eb7396-no color",
            "link-color-eb7396-x #12345",
            "link-color-eb7396-y #1234567"
        ]
    );
    let many = "a* #000000\n"
        .repeat(3)
        .lines()
        .map(str::to_owned)
        .chain((0..100).map(|at| format!("p{at} #000000")))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(color_switches(&many).len(), 50);
    assert_eq!(
        color_switches(&format!("{} #000000", "x".repeat(201))),
        Vec::<String>::new()
    );
}

#[test]
fn engines_are_known_or_https() {
    for engine in ENGINES {
        assert_eq!(
            engine_id(engine, "ignored", "ignored"),
            Some(engine.to_lowercase())
        );
    }
    let own = " https://example.com/?q= ";
    assert_eq!(
        engine_id(CUSTOM, own, "").as_deref(),
        Some("https://example.com/?q=")
    );
    assert_eq!(
        engine_id(CUSTOM, own, "My search").as_deref(),
        Some("https://example.com/?q= My search")
    );
    for address in ["", "http://example.com/?q=", "example.com", "file:///c:/"] {
        assert_eq!(engine_id(CUSTOM, address, "My search"), None);
    }
    assert_eq!(engine_id("evil", "https://example.com", ""), None);
}

#[test]
fn every_app_has_its_setting() {
    let module = include_str!("../../../modules/links-embeds/module.toml");
    for app in APPS {
        assert!(module.contains(&format!("\n{app} = {{ to = \"{app}\" }}")));
    }
}

#[test]
fn tooltips_read_like_discord_shows_them() {
    let names = [(77, "Her".to_owned())];
    for (content, wanted) in [
        ("<@77> and <@!5>", "@Her and @someone"),
        ("<@&1> in <#2> at <t:1:R>", "@role in #channel at (time)"),
        ("<a:wave:123><:ok:4>", ":wave::ok:"),
        (
            "a < b > c <https://x.example>",
            "a < b > c <https://x.example>",
        ),
        ("the end is ||he dies||!", "the end is (spoiler)!"),
        ("|||| and ||open", "(spoiler)open"),
        ("only ||open", "only ||open"),
        ("<", "<"),
        ("<@", "<@"),
        ("<@abc>", "<@abc>"),
        ("ü<é>", "ü<é>"),
    ] {
        assert_eq!(readable(content, &names), wanted);
    }
}

#[test]
fn a_tooltip_names_its_author_and_ends_in_time() {
    assert_eq!(tip("Her", " hi ", 0, &[]), "Her\nhi");
    assert_eq!(tip("Her", "", 0, &[]), "Her\nNo text");
    assert_eq!(tip("Her", "", 1, &[]), "Her\n1 file");
    assert_eq!(tip("Her", "", 3, &[]), "Her\n3 files");
    let long = tip("Her", &"ü".repeat(4_000), 0, &[]);
    assert_eq!(long.chars().count(), "Her\n".len() + TIP_MAX);
    assert!(long.ends_with('…'));
}
