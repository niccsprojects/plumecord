use plumecord_themes::imports::{
    EMOJI_SETS, Flat, MAX_DEPTH, MAX_FILE, MAX_FILES, MAX_TOTAL, Outcome, Refused, Walked, allowed,
    emoji_set, flatten, font_family,
};
use plumecord_themes::read::statements;

fn never(main: &str, base: Option<&str>) -> Flat {
    flatten(main, base, &mut |url: &str| -> Result<Vec<u8>, String> {
        panic!("fetched {url}")
    })
}

#[test]
fn emoji_replace_is_recognised() {
    let owner = "/**\n * @name Late Shift\n * @author mira\n * @version 2.1.0\n */\n\n\
        /*\n\tother set, off\n\
        \t@import url(https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/Google.css);\n*/\n\n\
        /* picked set */\n\
        @import url(https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/Apple.css);\n\
        /* end */";
    assert_eq!(emoji_set(owner), Some("Apple"));
    let base = "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/";
    assert_eq!(
        emoji_set(&format!("@import url('{base}Microsoft-3D.css');")),
        Some("Microsoft-3D")
    );
    for set in EMOJI_SETS {
        assert_eq!(
            emoji_set(&format!("@import \"{base}{set}.css\";")),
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
        assert_eq!(emoji_set(&css), None, "{css}");
    }
}
