use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_import::{Kind, Setup, Target, bundled_off, choices, parse, plan, reason, render};
use plumecord_manifest::{Backend, EXCLUDED, Index, Status, build_index};
use serde_json::{Value, json};

const ERASING: [(&str, &str); 1] = [("message-logger", "keepAcrossRestarts")];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_index() -> Index {
    let mut paths: Vec<_> = fs::read_dir(root().join("modules"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path().join("module.toml"))
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    let modules = paths
        .iter()
        .map(|path| {
            plumecord_manifest::parse(&fs::read_to_string(path).unwrap())
                .unwrap_or_else(|err| panic!("{}: {err}", path.display()))
        })
        .collect();
    build_index(modules).unwrap()
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

const EVERY_PLUGIN: [(Kind, &str); 2] = [
    (Kind::Vencord, "every-plugin"),
    (Kind::Equicord, "every-equicord-plugin"),
];

fn every_plugin(kind: Kind, name: &str) -> Setup {
    parse(
        kind,
        &fixtures().join("themes"),
        &fs::read(fixtures().join(name).with_extension("json")).unwrap(),
    )
    .unwrap()
}

#[test]
fn every_setting_has_a_rule() {
    let index = repo_index();
    let setups = EVERY_PLUGIN.map(|(kind, name)| every_plugin(kind, name));
    let missing: Vec<String> = setups
        .iter()
        .flat_map(|setup| &setup.plugins)
        .filter_map(|(name, plugin)| {
            let (_, toggle) = index.toggle_for_vencord(name)?;
            (toggle.status == Status::Shipped).then(|| {
                plugin
                    .settings
                    .keys()
                    .filter(|key| {
                        let inside = format!("{key}.");
                        toggle.import.get(name).is_none_or(|rules| {
                            !rules
                                .keys()
                                .any(|rule| rule == *key || rule.starts_with(&inside))
                        })
                    })
                    .map(|key| format!("{name} {key}"))
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect();
    assert!(missing.is_empty(), "no rule for {missing:?}");
}

#[test]
fn every_plugin_report_matches() {
    let fixtures = fixtures();
    let index = repo_index();
    let plugins = bundled_off(&index);
    for (kind, name) in EVERY_PLUGIN {
        let setup = every_plugin(kind, name);
        let report = render(
            &plan(
                &setup,
                &Target {
                    index: &index,
                    plugins: &plugins,
                    specs: None,
                },
            )
            .report,
        );
        let golden = fixtures.join(name).with_extension("report");
        if std::env::var_os("PLUMECORD_BLESS").is_some() {
            fs::write(&golden, &report).unwrap();
            continue;
        }
        let expected = fs::read_to_string(&golden).unwrap().replace("\r\n", "\n");
        assert_eq!(
            report, expected,
            "the report changed, rerun with PLUMECORD_BLESS=1 and read the diff"
        );
    }
}

#[test]
fn every_exclusion_has_a_reason() {
    let missing: Vec<&str> = EXCLUDED
        .iter()
        .copied()
        .filter(|name| reason(name).is_none())
        .collect();
    assert!(missing.is_empty(), "no reason for {missing:?}");
}

#[test]
fn every_dropped_name_has_a_reason_or_a_toggle() {
    let map: Value = serde_json::from_str(
        &fs::read_to_string(root().join("crates/xtask/modules.json")).unwrap(),
    )
    .unwrap();
    let index = repo_index();
    let homeless: Vec<&str> = map["dropped"]
        .as_object()
        .unwrap()
        .keys()
        .flat_map(|names| names.split(',').map(str::trim))
        .filter(|name| reason(name).is_none() && index.toggle_for_vencord(name).is_none())
        .collect();
    assert!(homeless.is_empty(), "no reason or toggle for {homeless:?}");
}

#[test]
fn withheld_key_keeps_the_plumecord_value() {
    let setup = parse(
        Kind::Vencord,
        Path::new("themes"),
        &fs::read(fixtures().join("secrets.json")).unwrap(),
    )
    .unwrap();
    let index = repo_index();
    let plugins = bundled_off(&index);
    let plan = plan(
        &setup,
        &Target {
            index: &index,
            plugins: &plugins,
            specs: None,
        },
    );
    let current = json!({
        "settings": {
            "translate": { "deeplApiKey": "mine", "service": "deepl", "target": "de" }
        }
    });
    let file: Value = serde_json::from_slice(&choices(
        current.to_string().as_bytes(),
        &plan,
        &BTreeSet::new(),
        &index,
    ))
    .unwrap();
    assert_eq!(
        file["settings"]["translate"],
        json!({ "deeplApiKey": "mine", "service": "deepl", "target": "en" })
    );
}

#[test]
fn no_rule_erases_saved_data() {
    let index = repo_index();
    let erasing: Vec<String> = index
        .modules
        .iter()
        .flat_map(|module| module.toggles.iter().map(move |toggle| (module, toggle)))
        .flat_map(|(module, toggle)| {
            let backing = match &toggle.backend {
                Backend::Module => module.id.as_str(),
                Backend::SunbirdPlugin { name, .. } => name.as_str(),
            };
            toggle.import.iter().flat_map(move |(supplier, rules)| {
                rules.iter().filter_map(move |(key, rule)| {
                    let to = rule.to.as_deref()?;
                    ERASING
                        .contains(&(backing, to))
                        .then(|| format!("{supplier} {key}"))
                })
            })
        })
        .collect();
    assert!(erasing.is_empty(), "these erase saved data: {erasing:?}");
}

#[test]
fn a_mirror_is_never_carried_nor_named() {
    let setup = parse(
        Kind::Equicord,
        Path::new("themes"),
        br#"{ "plugins": { "FixEmbeds": { "enabled": true, "twitterDomain": "gone.example" } } }"#,
    )
    .unwrap();
    let index = repo_index();
    let plan = plan(
        &setup,
        &Target {
            index: &index,
            plugins: &bundled_off(&index),
            specs: None,
        },
    );
    let report = render(&plan.report);
    assert!(
        report.contains("Plumecord uses its default mirror"),
        "{report}"
    );
    assert!(!report.contains("gone.example"), "{report}");
    assert!(
        plan.settings
            .get("fix-embeds")
            .is_none_or(|settings| !settings.contains_key("twitterDomain"))
    );
}

#[test]
fn message_box_plugins_carry_their_state_and_lists() {
    let settings = |kind, json: &[u8], plugin: &str| {
        let setup = parse(kind, Path::new("themes"), json).unwrap();
        let index = repo_index();
        let plugins = bundled_off(&index);
        let plan = plan(
            &setup,
            &Target {
                index: &index,
                plugins: &plugins,
                specs: None,
            },
        );
        let file: Value =
            serde_json::from_slice(&choices(b"{}", &plan, &BTreeSet::new(), &index)).unwrap();
        file["settings"][plugin].clone()
    };
    for (kind, stored, kept) in [
        (Kind::Vencord, "false", "none"),
        (Kind::Vencord, "true", "channels"),
        (Kind::Equicord, r#""none""#, "none"),
        (Kind::Equicord, r#""restarts""#, "restarts"),
    ] {
        let json = format!(
            r#"{{ "plugins": {{ "SilentMessageToggle": {{ "enabled": true, "persistState": {stored} }} }} }}"#
        );
        assert_eq!(
            settings(kind, json.as_bytes(), "silent-message-toggle"),
            json!({ "persistState": kept }),
            "{stored}"
        );
    }
    assert_eq!(
        settings(
            Kind::Equicord,
            br#"{ "plugins": { "SilentTyping": { "enabled": true, "chatIconLeftClickAction": "channel" } } }"#,
            "silent-typing",
        ),
        json!({ "chatIconLeftClickAction": "channel" })
    );
    assert_eq!(
        settings(
            Kind::Equicord,
            br#"{ "plugins": { "SilentTyping": { "enabled": true, "chatIcon": true, "enabledGlobally": true, "disabledLocations": "7", "showIcon": false, "isEnabled": false, "showTypingIn": "" } } }"#,
            "silent-typing",
        ),
        json!({
            "show_button": true,
            "enabled": true,
            "disabledLocations": "7",
            "chatIconLeftClickAction": "channel",
        }),
        "what Equicord wrote counts, not what is left from Vencord"
    );
    assert_eq!(
        settings(
            Kind::Vencord,
            br#"{ "plugins": { "SilentTyping": { "enabled": true, "showIcon": false, "isEnabled": false, "showTypingIn": "9" } } }"#,
            "silent-typing",
        ),
        json!({ "show_button": false, "enabled": false, "disabledLocations": "9" })
    );
    assert_eq!(
        settings(
            Kind::Vencord,
            br#"{ "plugins": { "NoReplyMention": { "enabled": true, "userList": "7,8", "roleList": "90", "shouldPingListed": false, "inverseShiftReply": true } } }"#,
            "no-reply-mention",
        ),
        json!({
            "userList": "7,8",
            "roleList": "90",
            "shouldPingListed": "never",
            "inverseShiftReply": true,
        })
    );
}

#[test]
fn the_log_window_only_adds_to_what_the_logger_ignores() {
    let kept = |logger: Value, enhanced: Value| {
        let entries = json!({ "MessageLogger": logger, "MessageLoggerEnhanced": enhanced });
        let setup = parse(
            Kind::Equicord,
            Path::new("themes"),
            json!({ "plugins": entries }).to_string().as_bytes(),
        )
        .unwrap();
        let index = repo_index();
        let plan = plan(
            &setup,
            &Target {
                index: &index,
                plugins: &bundled_off(&index),
                specs: None,
            },
        );
        let report = render(&plan.report);
        assert!(!report.contains("Ignore"), "{report}");
        let file: Value =
            serde_json::from_slice(&choices(b"{}", &plan, &BTreeSet::new(), &index)).unwrap();
        let kept = &file["settings"]["message-logger"];
        ["ignoreBots", "ignoreSelf", "ignoreMuted"].map(|key| kept[key].clone())
    };
    let logger = json!({ "enabled": true, "ignoreBots": true, "ignoreSelf": false });
    let enhanced = |on, ignore| {
        json!({
            "enabled": on, "ignoreBots": ignore, "ignoreSelf": ignore,
            "ignoreMutedChannels": ignore,
        })
    };
    assert_eq!(
        kept(logger.clone(), enhanced(true, true)),
        [json!(true), json!(true), json!(true)]
    );
    assert_eq!(
        kept(logger.clone(), enhanced(true, false)),
        [json!(true), json!(false), json!(false)]
    );
    assert_eq!(
        kept(logger, enhanced(false, true)),
        [json!(true), json!(false), Value::Null],
        "what is off changes nothing for the logger"
    );
}

#[test]
fn text_replace_carries_both_lists_as_one() {
    let rules = |json: &str| {
        let setup = parse(Kind::Vencord, Path::new("themes"), json.as_bytes()).unwrap();
        let index = repo_index();
        let plugins = bundled_off(&index);
        let plan = plan(
            &setup,
            &Target {
                index: &index,
                plugins: &plugins,
                specs: None,
            },
        );
        let file: Value =
            serde_json::from_slice(&choices(b"{}", &plan, &BTreeSet::new(), &index)).unwrap();
        file["settings"]["text-replace"]["rules"].clone()
    };
    let both = rules(
        r#"{ "plugins": { "TextReplace": { "enabled": true,
            "stringRules": [
                { "find": "brb", "replace": "be right back", "onlyIfIncludes": "", "id": "a" },
                { "find": "", "replace": "", "onlyIfIncludes": "", "id": "b" }
            ],
            "regexRules": [
                { "find": "/colou?r/gi", "replace": "hue", "onlyIfIncludes": "x", "id": "c" }
            ] } } }"#,
    );
    assert_eq!(
        serde_json::from_str::<Value>(both.as_str().unwrap()).unwrap(),
        json!({
            "stringRules": [{ "find": "brb", "replace": "be right back", "onlyIfIncludes": "" }],
            "regexRules": [{ "find": "/colou?r/gi", "replace": "hue", "onlyIfIncludes": "x" }],
        })
    );
    let empty = r#"[{ "find": "", "replace": "", "onlyIfIncludes": "", "id": "b" }]"#;
    assert_eq!(
        rules(&format!(
            r#"{{ "plugins": {{ "TextReplace": {{ "enabled": true, "stringRules": {empty}, "regexRules": {empty} }} }} }}"#
        )),
        Value::Null
    );
}

#[test]
fn a_number_as_client_theme_color_is_reported_and_not_written() {
    let index = repo_index();
    let plugins = bundled_off(&index);
    let specs: plumecord_import::Specs = [(
        "client-theme".to_owned(),
        [("color".to_owned(), plumecord_import::SettingKind::Text)].into(),
    )]
    .into();

    let odd = parse(
        Kind::Vencord,
        Path::new("themes"),
        br#"{ "plugins": { "ClientTheme": { "enabled": true, "color": 3224376, "resetColor": true } } }"#,
    )
    .unwrap();
    let plan = plumecord_import::plan(
        &odd,
        &Target {
            index: &index,
            plugins: &plugins,
            specs: Some(&specs),
        },
    );
    assert!(!plan.settings.contains_key("client-theme"));
    let skipped = plan
        .report
        .iter()
        .find(|section| section.title == "Settings not carried over")
        .unwrap();
    assert_eq!(
        skipped.lines,
        [
            "ClientTheme, Color: 3224376 has no match in Plumecord",
            "ClientTheme: Plumecord has no setting for Reset Color"
        ]
    );
}

#[test]
fn a_setting_never_written_keeps_what_the_old_mod_did() {
    let index = repo_index();
    let plugins = bundled_off(&index);
    let settings = |kind, entries: Value| {
        let setup = parse(
            kind,
            Path::new("themes"),
            json!({ "plugins": entries }).to_string().as_bytes(),
        )
        .unwrap();
        let plan = plan(
            &setup,
            &Target {
                index: &index,
                plugins: &plugins,
                specs: None,
            },
        );
        let lost = plan
            .report
            .iter()
            .filter(|section| section.title == "Settings not carried over")
            .count();
        assert_eq!(lost, 0, "{:?}", plan.report);
        let file: Value =
            serde_json::from_slice(&choices(b"{}", &plan, &BTreeSet::new(), &index)).unwrap();
        file["settings"].clone()
    };
    let on = json!({ "enabled": true });
    let vencord = json!({
        "NewGuildSettings": on, "SilentMessageToggle": on,
        "SilentTyping": on, "TextReplace": on
    });
    for kind in [Kind::Vencord, Kind::Vesktop] {
        assert_eq!(
            settings(kind, vencord.clone()),
            json!({
                "new-guild-settings": { "mobilePush": false },
                "silent-message-toggle": { "persistState": "none" },
                "silent-typing": { "show_button": false },
            })
        );
    }
    let equicord = json!({
        "BetterForwards": on, "NewGuildSettings": on,
        "ReadAllNotificationsButton": on, "ShowMeYourName": on, "SilentMessageToggle": on,
        "SilentTyping": on
    });
    for kind in [Kind::Equicord, Kind::Equibop] {
        assert_eq!(
            settings(kind, equicord.clone()),
            json!({
                "send-and-forget": { "dontFollowForwards": false },
                "read-all": { "look": "icon" },
                "show-me-your-name": { "friendNicknames": "always", "mode": "nick-user" },
                "silent-message-toggle": { "persistState": "none" },
                "silent-typing": { "chatIconLeftClickAction": "channel" },
            })
        );
    }
    assert_eq!(
        settings(
            Kind::Vencord,
            json!({
                "NewGuildSettings": { "enabled": true, "mobilePush": true },
                "SilentTyping": { "enabled": false }
            })
        ),
        json!({ "new-guild-settings": { "mobilePush": true } }),
        "what was written stays, and what is off gets nothing"
    );
}

#[test]
fn features_that_never_ran_take_their_settings_along() {
    let index = repo_index();
    let plugins = bundled_off(&index);
    let never_ran: plumecord_import::Specs = plugins
        .iter()
        .map(|plugin| (plugin.name.clone(), std::collections::BTreeMap::new()))
        .collect();
    let every = parse(
        Kind::Vencord,
        Path::new("themes"),
        br#"{ "plugins": {
            "NewGuildSettings": { "enabled": true, "mobilePush": true },
            "BlurNSFW": { "enabled": true, "blurAmount": 25 },
            "MessageLogger": { "enabled": true, "ignoreBots": true, "deleteStyle": "overlay" }
        } }"#,
    )
    .unwrap();
    let plan = plan(
        &every,
        &Target {
            index: &index,
            plugins: &plugins,
            specs: Some(&never_ran),
        },
    );
    assert!(
        plan.report
            .iter()
            .all(|section| section.title != "Settings not carried over"),
        "{:?}",
        plan.report
    );
    let file: Value =
        serde_json::from_slice(&choices(b"{}", &plan, &BTreeSet::new(), &index)).unwrap();
    assert_eq!(file["settings"]["new-guild-settings"]["mobilePush"], true);
    assert_eq!(file["settings"]["blur-nsfw"]["blurAmount"], 25.0);
    assert_eq!(file["settings"]["message-logger"]["ignoreBots"], true);
    assert_eq!(file["settings"]["message-logger"]["deleteStyle"], "overlay");
}
