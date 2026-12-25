use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use plumecord_import::{
    Install, Kind, MAX_BYTES, ReadError, Roots, Setup, Withheld, find, looks_secret, parse, read,
};
use serde_json::json;

const FIXTURE: &[u8] = include_bytes!("fixtures/secrets.json");
const TOKEN: &str = "SYNTHETICxTOKENxPARTxONE.Gabcde.SYNTHETICxTOKENxPARTxTWO";

fn themes() -> PathBuf {
    PathBuf::from("themes")
}

fn setup() -> Setup {
    parse(Kind::Vencord, &themes(), FIXTURE).unwrap()
}

fn debug(setup: &Setup) -> String {
    format!("{setup:?}")
}

fn withheld(plugin: Option<&str>, key: &str) -> Withheld {
    Withheld {
        plugin: plugin.map(str::to_owned),
        key: key.to_owned(),
    }
}

fn install_in(root: &Path, bytes: &[u8]) -> Install {
    let base = root.join(Kind::Vencord.folder());
    fs::create_dir_all(base.join("settings")).unwrap();
    fs::create_dir_all(base.join("themes")).unwrap();
    let settings = base.join("settings").join("settings.json");
    fs::write(&settings, bytes).unwrap();
    Install {
        kind: Kind::Vencord,
        settings,
        themes: base.join("themes"),
    }
}

#[test]
fn cloud_section_is_never_read() {
    let setup = setup();
    let text = debug(&setup);
    assert!(!text.contains("cloud"), "{text}");
    assert_eq!(setup.other_core, [""; 0]);
}

#[test]
fn secret_keys_are_withheld_by_name_only() {
    let setup = setup();
    assert!(
        setup
            .withheld
            .contains(&withheld(Some("Translate"), "deeplApiKey"))
    );
    assert!(
        !setup.plugins["Translate"]
            .settings
            .contains_key("deeplApiKey")
    );
    assert_eq!(setup.plugins["Translate"].settings["receivedOutput"], "en");
    assert!(
        setup
            .withheld
            .contains(&withheld(Some("SomePlugin"), "profile"))
    );
    let text = debug(&setup);
    assert!(!text.contains("key-marker-2"), "{text}");
    assert!(!text.contains("key-marker-3"), "{text}");
}

#[test]
fn token_shaped_values_are_withheld() {
    let setup = setup();
    for key in ["note", "nested", "list"] {
        assert!(
            setup.withheld.contains(&withheld(Some("SomePlugin"), key)),
            "{key}"
        );
    }
    assert_eq!(
        setup.plugins["SomePlugin"].settings,
        BTreeMap::from([("greeting".to_owned(), json!("hello"))])
    );
    let text = debug(&setup);
    assert!(!text.contains("SYNTHETIC"), "{text}");
    let serialized = serde_json::to_string(&setup.plugins).unwrap();
    assert!(!serialized.contains("SYNTHETIC"));
}

#[test]
fn token_shaped_keys_are_hidden() {
    let bytes = format!(
        r#"{{"{TOKEN}":1,"plugins":{{"{TOKEN}":{{"enabled":true}},"A":{{"{TOKEN}":true}}}}}}"#
    );
    let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
    let text = debug(&setup);
    assert!(!text.contains("SYNTHETIC"), "{text}");
    assert_eq!(setup.plugins.len(), 1);
    assert_eq!(setup.other_core, [""; 0]);
    assert!(setup.withheld.contains(&withheld(Some("A"), "(hidden)")));
}

#[test]
fn secret_patterns_are_recognised() {
    assert!(looks_secret(&json!(TOKEN)));
    assert!(looks_secret(&json!(format!("my token is {TOKEN} ok"))));
    assert!(looks_secret(&json!(format!("mfa.{}", "a".repeat(40)))));
    assert!(looks_secret(&json!(
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2ln"
    )));
    assert!(looks_secret(&json!([1, [{"x": TOKEN}]])));
    assert!(looks_secret(&json!({"apiKey": "plain"})));
    assert!(looks_secret(&json!({ TOKEN: 1 })));
    assert!(!looks_secret(&json!("mfa.short")));
    assert!(!looks_secret(&json!("eyJ.only-one")));
    assert!(!looks_secret(&json!("short.parts.here")));
    assert!(!looks_secret(&json!("https://example.com/some.file.css")));
    assert!(!looks_secret(
        &json!({"showAuthor": true, "list": ["a", 1]})
    ));
}

#[test]
fn token_next_to_a_dot_is_withheld() {
    let mfa = format!("mfa.{}", "a".repeat(40));
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2ln";
    for text in [
        format!("my token is {TOKEN}."),
        format!("...{TOKEN}"),
        format!("x.{TOKEN}"),
        format!("x.{mfa}"),
        format!("x.{jwt}"),
        format!("see:{TOKEN}..."),
        format!("jwt-{jwt}"),
    ] {
        assert!(looks_secret(&json!(text)), "{text}");
        let bytes = json!({"plugins": {"A": {"note": text}}}).to_string();
        let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
        assert_eq!(setup.withheld, [withheld(Some("A"), "note")], "{text}");
    }
}

#[test]
fn common_credentials_are_withheld() {
    for value in [
        json!("https://discord.com/api/webhooks/123456789012345678/abcDEF-ghi_jkl"),
        json!("https://canary.discordapp.com/api/v10/webhooks/1234/abc"),
        json!("Bearer abcdefghij0123456789"),
        json!("authorization: bearer abcdefghij0123456789"),
        json!(format!("ghp_{}", "a".repeat(36))),
        json!(format!("github_pat_{}", "a".repeat(30))),
        json!(format!("sk-proj-{}", "a".repeat(30))),
        json!(format!("xoxb-{}", "1".repeat(30))),
        json!(format!("AIza{}", "a".repeat(35))),
        json!("AKIAABCDEFGHIJKLMNOP"),
        json!(format!("glpat-{}", "a".repeat(20))),
    ] {
        assert!(looks_secret(&value), "{value}");
        let bytes = json!({"plugins": {"A": {"url": value}}}).to_string();
        let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
        assert_eq!(setup.withheld, [withheld(Some("A"), "url")], "{value}");
    }
    for key in [
        "key",
        "auth",
        "accessKey",
        "refresh",
        "bearer",
        "signingKey",
    ] {
        let bytes = json!({"plugins": {"A": {key: "opaque"}}}).to_string();
        let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
        assert_eq!(setup.withheld, [withheld(Some("A"), key)], "{key}");
        assert!(looks_secret(&json!({ key: "opaque" })), "{key}");
    }
    for harmless in [
        json!("Bot messages are hidden"),
        json!("sk-SK"),
        json!("https://discord.com/developers/docs/resources/webhook"),
        json!({"keybind": "ctrl+k", "author": "x", "hotkey": "F1"}),
    ] {
        assert!(!looks_secret(&harmless), "{harmless}");
    }
}

#[test]
fn theme_link_with_a_token_is_withheld() {
    let setup = setup();
    assert!(setup.withheld.contains(&withheld(None, "themeLinks")));
    assert_eq!(setup.themes, 2);
    assert!(!debug(&setup).contains("token=abc"));
    for link in [
        "x.example/a.css",
        "http://user:pw@x.example/a.css",
        "http://x.example/a.css?token=abc",
        "https://user:pw@x.example/a.css",
        "https://x.example/a.css#access_token=abc",
        "https://x.example/a.css?a=1&Api-Key=abc",
        &format!("https://x.example/a.css?t={TOKEN}"),
        &format!("https://x.example/{TOKEN}/a.css"),
    ] {
        let bytes = json!({"plugins": {}, "themeLinks": [link]}).to_string();
        let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
        assert_eq!(setup.themes, 0, "{link}");
        assert_eq!(setup.withheld, [withheld(None, "themeLinks")], "{link}");
    }
}

#[test]
fn theme_names_cannot_leave_the_themes_folder() {
    let bytes = json!({"plugins": {}, "enabledThemes": ["..", ".", "", ".css", "C:x.css", "a\\b.css", "../x.css", "a/b.css", "CON", "nul.css", "com1.theme.css", "a.css. ", "x.css ", "theme.txt"]})
        .to_string();
    let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
    assert_eq!(setup.themes, 0);
}

#[test]
fn core_settings_somebody_chose_are_named() {
    let setup = setup();
    assert_eq!(setup.auto_update, Some(true));
    assert!(setup.quick_css);
    assert_eq!(setup.other_core, [""; 0]);
    assert!(!debug(&setup).contains("bottom-right"));
    let bytes = json!({
        "plugins": {},
        "eagerPatches": true,
        "nativeTitleBar": true,
        "winNativeTitleBar": true,
        "windowsMaterial": "mica",
        "transparent": false,
        "uiElements": { "chatBarButtons": { "Translate": { "enabled": false } } }
    });
    let setup = parse(Kind::Vencord, &themes(), bytes.to_string().as_bytes()).unwrap();
    assert_eq!(
        setup.other_core,
        [
            "Windows title bar",
            "hidden chat and message buttons",
            "window material"
        ]
    );
}

#[test]
fn tag_names_are_no_secrets_but_their_texts_are_still_read() {
    let tags = |text: &str| {
        let bytes = json!({ "plugins": {
            "MoreUserTags": {
                "enabled": true,
                "showWebhookTagFully": true,
                "webhookUrl": "x",
                "tagSettings": { "WEBHOOK": { "text": text, "showInChat": true } }
            },
            "Other": { "tagSettings": { "WEBHOOK": { "text": text } } }
        } })
        .to_string();
        parse(Kind::Equicord, &themes(), bytes.as_bytes()).unwrap()
    };
    let setup = tags("Hook");
    let kept = &setup.plugins["MoreUserTags"].settings;
    assert_eq!(kept["showWebhookTagFully"], json!(true));
    assert_eq!(kept["tagSettings"]["WEBHOOK"]["text"], json!("Hook"));
    assert_eq!(
        setup.withheld,
        [
            withheld(Some("MoreUserTags"), "webhookUrl"),
            withheld(Some("Other"), "tagSettings"),
        ]
    );
    let secret = "aB3".repeat(22);
    for text in [
        TOKEN,
        "https://discord.com/api/webhooks/123456789012345678/abcDEF-ghi_jkl",
        "https%3A%2F%2Fdiscord.com%2Fapi%2Fwebhooks%2F123456789012345678%2Fabc",
        &secret,
    ] {
        let setup = tags(text);
        assert!(
            setup
                .withheld
                .contains(&withheld(Some("MoreUserTags"), "tagSettings")),
            "{text}"
        );
        assert!(!debug(&setup).contains(text), "{text}");
    }
}

#[test]
fn only_the_known_places_may_be_named_after_a_webhook() {
    for (key, value) in [
        ("showWebhookTagFully", json!("abc")),
        ("showWebhookTagFully", json!(["abc"])),
        ("tagSettings", json!({ "WEBHOOK": "abc" })),
        ("tagSettings", json!({ "WEBHOOK": { "webhookUrl": "abc" } })),
        ("tagSettings", json!({ "WEBHOOK": { "token": "abc" } })),
        (
            "tagSettings",
            json!({ "OWNER": { "WEBHOOK": { "text": "abc" } } }),
        ),
        ("tagSettings", json!({ "token": "abc" })),
    ] {
        let bytes = json!({ "plugins": { "MoreUserTags": { key: value } } }).to_string();
        let setup = parse(Kind::Equicord, &themes(), bytes.as_bytes()).unwrap();
        assert_eq!(
            setup.withheld,
            [withheld(Some("MoreUserTags"), key)],
            "{bytes}"
        );
        assert!(!debug(&setup).contains("abc"), "{bytes}");
    }
}

#[test]
fn the_phoenix_block_is_not_called_missing() {
    let bytes = json!({"plugins": {}, "blockPhoenix": true, "frameless": true}).to_string();
    let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
    assert_eq!(setup.other_core, ["no window frame"]);
}

#[test]
fn what_nobody_set_is_left_out() {
    let bytes = json!({ "plugins": { "Translate": {
        "enabled": true, "isFavorite": true, "deeplApiKey": "", "kagiSession": null, "service": "deepl"
    } } });
    let setup = parse(Kind::Vencord, &themes(), bytes.to_string().as_bytes()).unwrap();
    assert_eq!(setup.withheld, []);
    let settings = &setup.plugins["Translate"].settings;
    assert_eq!(settings.keys().collect::<Vec<_>>(), ["service"]);
}

#[test]
fn only_theme_links_that_are_on_count() {
    let link = "https://a.example/a.css";
    let bytes = |on: &[&str]| {
        json!({ "plugins": {}, "themeLinks": [link], "enabledThemeLinks": on }).to_string()
    };
    for (on, themes_on) in [(&[][..], 0), (&[link][..], 1)] {
        let setup = parse(Kind::Equicord, &themes(), bytes(on).as_bytes()).unwrap();
        assert_eq!(setup.themes, themes_on);
    }
}

#[test]
fn an_empty_quick_css_is_not_named() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("settings");
    fs::create_dir(&folder).unwrap();
    let install = Install {
        kind: Kind::Vencord,
        settings: folder.join("settings.json"),
        themes: root.path().join("themes"),
    };
    fs::write(&install.settings, r#"{"plugins":{},"useQuickCss":true}"#).unwrap();
    assert!(!read(&install).unwrap().quick_css);
    fs::write(folder.join("quickCss.css"), "").unwrap();
    assert!(!read(&install).unwrap().quick_css);
    fs::write(folder.join("quickCss.css"), "a{}").unwrap();
    assert!(read(&install).unwrap().quick_css);
}

#[test]
fn bom_is_accepted() {
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice(FIXTURE);
    assert_eq!(parse(Kind::Vencord, &themes(), &bytes).unwrap(), setup());
}

#[test]
fn missing_enabled_means_off() {
    let setup = setup();
    assert!(!setup.plugins["SomePlugin"].on);
    assert!(!setup.plugins["NoTypeTrust"].on);
    assert!(setup.plugins["Translate"].on);
    assert!(!setup.plugins["Translate"].settings.contains_key("enabled"));
    assert_eq!(setup.enabled(), 2);
}

#[test]
fn truncated_file_is_not_an_empty_setup() {
    let half = &FIXTURE[..FIXTURE.len() / 2];
    assert_eq!(
        parse(Kind::Vencord, &themes(), half),
        Err(ReadError::NotJson)
    );
    let root = tempfile::tempdir().unwrap();
    let install = install_in(root.path(), half);
    assert_eq!(read(&install), Err(ReadError::NotJson));
}

#[test]
fn settings_without_plugins_are_refused() {
    for bytes in [&b"[]"[..], b"\"x\"", b"{}", b"{\"plugins\": []}", b"null"] {
        let error = parse(Kind::Vencord, &themes(), bytes).unwrap_err();
        assert_eq!(error, ReadError::NoPlugins);
    }
}

#[test]
fn huge_file_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let install = install_in(root.path(), b"");
    fs::File::options()
        .write(true)
        .open(&install.settings)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    let error = read(&install).unwrap_err();
    assert_eq!(error, ReadError::TooLarge);
}

#[test]
fn missing_file_is_gone() {
    let root = tempfile::tempdir().unwrap();
    let install = Install {
        kind: Kind::Vencord,
        settings: root.path().join("settings.json"),
        themes: root.path().join("themes"),
    };
    let error = read(&install).unwrap_err();
    assert_eq!(error, ReadError::Missing);
}

#[test]
fn folder_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let install = Install {
        kind: Kind::Vencord,
        settings: root.path().to_owned(),
        themes: root.path().join("themes"),
    };
    let error = read(&install).unwrap_err();
    assert_eq!(error, ReadError::NotAFile);
}

#[cfg(windows)]
#[test]
fn windows_link_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("real.json");
    fs::write(&real, FIXTURE).unwrap();
    let dir = root.path().join("Vencord").join("settings");
    fs::create_dir_all(&dir).unwrap();
    if std::os::windows::fs::symlink_file(&real, dir.join("settings.json")).is_err() {
        return;
    }
    assert_eq!(
        find(&Roots(Some(root.path().to_owned()))),
        Vec::<Install>::new()
    );
    let install = Install {
        kind: Kind::Vencord,
        settings: dir.join("settings.json"),
        themes: root.path().join("Vencord").join("themes"),
    };
    assert_eq!(read(&install), Err(ReadError::NotAFile));
}

#[test]
fn deep_json_is_not_json() {
    let deep = format!(
        "{{\"plugins\":{{}},\"x\":{}{}}}",
        "[".repeat(200),
        "]".repeat(200)
    );
    assert_eq!(
        parse(Kind::Vencord, &themes(), deep.as_bytes()),
        Err(ReadError::NotJson)
    );
}

#[cfg(unix)]
#[test]
fn link_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("real.json");
    fs::write(&real, FIXTURE).unwrap();
    let dir = root.path().join("Vencord").join("settings");
    fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("settings.json")).unwrap();
    assert_eq!(
        find(&Roots(Some(root.path().to_owned()))),
        Vec::<Install>::new()
    );
    let install = Install {
        kind: Kind::Vencord,
        settings: dir.join("settings.json"),
        themes: root.path().join("Vencord").join("themes"),
    };
    assert_eq!(read(&install), Err(ReadError::NotAFile));
}

type Listing = Vec<(PathBuf, Option<Vec<u8>>, SystemTime)>;

fn listing(dir: &Path, out: &mut Listing) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let meta = fs::symlink_metadata(&path).unwrap();
        let modified = meta.modified().unwrap();
        if meta.is_dir() {
            out.push((path.clone(), None, modified));
            listing(&path, out);
        } else {
            out.push((path.clone(), Some(fs::read(&path).unwrap()), modified));
        }
    }
}

#[test]
fn reading_leaves_the_vencord_folder_untouched() {
    let root = tempfile::tempdir().unwrap();
    let install = install_in(root.path(), FIXTURE);
    fs::write(install.themes.join("good.theme.css"), b"body{}").unwrap();
    fs::write(install.settings.with_file_name("quickCss.css"), b"a{}").unwrap();
    let mut before = Vec::new();
    listing(root.path(), &mut before);

    let found = find(&Roots(Some(root.path().to_owned())));
    assert_eq!(found, std::slice::from_ref(&install));
    let setup = read(&found[0]).unwrap();
    assert_eq!(
        setup,
        parse(Kind::Vencord, &install.themes, FIXTURE).unwrap()
    );

    let mut after = Vec::new();
    listing(root.path(), &mut after);
    assert_eq!(before, after);
}

const EMOJI_THEME: &[u8] = include_bytes!("fixtures/themes/EmojiReplace.theme.css");

fn with_themes(enabled: &[&str], links: &[&str]) -> Vec<u8> {
    json!({ "plugins": {}, "enabledThemes": enabled, "themeLinks": links })
        .to_string()
        .into_bytes()
}

#[test]
fn emoji_replace_file_and_link_still_become_the_emoji_set() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("EmojiReplace.theme.css"), EMOJI_THEME).unwrap();
    let setup = parse(
        Kind::Vencord,
        root.path(),
        &with_themes(&["EmojiReplace.theme.css"], &[]),
    )
    .unwrap();
    assert_eq!(setup.themes, 0);
    let plugin = &setup.plugins["EmojiReplace"];
    assert!(plugin.on);
    assert_eq!(plugin.settings, [("set".to_owned(), json!("Apple"))].into());

    let base = "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base";
    let set = format!("{base}/Google.css");
    let unknown = format!("{base}/Nokia.css");
    let setup = parse(
        Kind::Vencord,
        root.path(),
        &with_themes(&[], &[&set, &unknown]),
    )
    .unwrap();
    assert_eq!(setup.themes, 1);
    assert_eq!(
        setup.plugins["EmojiReplace"].settings,
        [("set".to_owned(), json!("Google"))].into()
    );
}

#[test]
fn themes_are_counted_not_stored() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("folder.css")).unwrap();
    fs::write(root.path().join("binary.theme.css"), [0xff, 0xfe, 0x00]).unwrap();
    fs::write(
        root.path().join("night.theme.css"),
        "@import url(https://a.github.io/one.css);",
    )
    .unwrap();
    let names = [
        "gone.theme.css",
        "folder.css",
        "binary.theme.css",
        "night.theme.css",
    ];
    let links = [
        "@light https://x.example/day.theme.css",
        "@dark https://y.example/night.theme.css",
        "@light http://x.example/a.css",
        "https://127.0.0.1/a.css",
    ];
    let setup = parse(Kind::Vencord, root.path(), &with_themes(&names, &links)).unwrap();
    assert_eq!(setup.themes, 8);
    assert!(!setup.plugins.contains_key("EmojiReplace"));
    let text = debug(&setup);
    for kept in ["night", "github.io", "x.example", "127.0.0.1"] {
        assert!(!text.contains(kept), "{text}");
    }
    let bad = "@sepia https://x.example/a.css";
    let setup = parse(Kind::Vencord, &themes(), &with_themes(&[], &[bad])).unwrap();
    assert_eq!(setup.themes, 0);
}
