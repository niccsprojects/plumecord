use std::collections::BTreeMap;

use plumecord_import::{
    Chosen, Kind, Plan, Plugin, SettingKind, Setup, Specs, Target, Withheld, plan, render,
};
use plumecord_manifest::Index;
use plumecord_settings_ui::model::PluginView;
use serde_json::{Value, json};

fn shipped(id: &str, title: &str, extra: &Value) -> Value {
    let mut toggle = json!({
        "id": id,
        "title": title,
        "description": "Something long enough to explain",
        "shows": "Something visible somewhere in Discord",
        "risk": ["cosmetic"],
        "default": false,
        "status": "shipped"
    });
    for (key, value) in extra.as_object().unwrap() {
        toggle[key] = value.clone();
    }
    toggle
}

fn index() -> Index {
    let index = json!({
        "schema": 1,
        "modules": [
            {
                "id": "chat",
                "name": "Chat",
                "summary": "Chat helpers",
                "tier": "P1",
                "version": "0.1.0",
                "authors": [],
                "toggle": [
                    shipped("ClearUrls", "Clean links", &json!({
                        "vencord": ["ClearURLs"],
                        "backend": { "sunbird-plugin": { "name": "clear-urls" } },
                        "import": { "ClearURLs": {
                            "keep": { "to": "keep" },
                            "mode": { "to": "mode", "values": { "0": "strict" } },
                            "extra": { "skip": "Phoenix has no such list" },
                            "speed": { "skip": "Phoenix has one speed", "same": ["2", "fast"] },
                            "always": { "skip": "Phoenix always does this", "same": ["true"] },
                            "parts": {
                                "skip": "Phoenix cleans both parts",
                                "same": ["0"],
                                "off": { "1": "queries", "2": "paths" }
                            },
                            "sites.WEB.on": { "to": "webOn" },
                            "sites.WEB.name": { "to": "webName" },
                            "sites.APP.on": { "skip": "Phoenix cleans links in every app" }
                        } }
                    })),
                    shipped("ReadAll", "Mark all read", &json!({})),
                    shipped("KeywordNotify", "Keyword notify", &json!({})),
                    shipped("NoAds", "Hide ads", &json!({})),
                    shipped("BetterYouTubeEmbeds", "Better YouTube embeds", &json!({
                        "vencord": ["BetterYouTubeEmbeds", "FixYoutubeEmbeds", "YoutubeAdblock"],
                        "import": { "YoutubeAdblock": { "level": { "to": "level" } } }
                    })),
                    shipped("PaidThemes", "Paid themes", &json!({
                        "risk": ["account-risk"],
                        "paid-unlock": true
                    })),
                    shipped("NoQuestions", "No questions", &json!({
                        "confirm": "Discord no longer asks you. Turn it on anyway?"
                    })),
                    shipped("OwnCopy", "Own copy", &json!({
                        "backend": { "sunbird-plugin": { "name": "own-copy" } }
                    })),
                    shipped("Alerts", "Alerts", &json!({
                        "backend": { "sunbird-plugin": { "name": "alerts" } }
                    })),
                    shipped("Devices", "Devices", &json!({
                        "import": { "Devices": {
                            "watch": { "toggle": "Alerts" },
                            "every": { "toggle": "Alerts", "to": "interval" }
                        } }
                    })),
                    shipped("Gone", "Gone plugin", &json!({
                        "backend": { "sunbird-plugin": { "name": "gone" } }
                    })),
                    {
                        "id": "Translate",
                        "title": "Translate",
                        "description": "",
                        "risk": ["cosmetic"],
                        "default": false,
                        "status": "planned"
                    },
                    {
                        "id": "ImageZoom",
                        "title": "Image zoom",
                        "description": "",
                        "shows": "Discord's media viewer zooms images itself. Open an image, then press Zoom In.",
                        "risk": ["cosmetic"],
                        "default": false,
                        "status": "native",
                        "vencord": ["ImageZoom", "Zoomify"]
                    }
                ]
            },
            {
                "id": "message-logger",
                "name": "Message Logger",
                "summary": "Keeps messages",
                "tier": "P1",
                "version": "0.1.0",
                "authors": [],
                "toggle": [
                    shipped("MessageLogger", "Keep deleted messages", &json!({})),
                    shipped("MessageLoggerEnhanced", "Message log window", &json!({}))
                ]
            }
        ]
    });
    Index::from_json(&serde_json::to_vec(&index).unwrap()).unwrap()
}

fn view(name: &str, on: bool, bundled: bool, switches: &[(&str, bool)]) -> PluginView {
    PluginView {
        name: name.to_owned(),
        on,
        bundled,
        switches: switches
            .iter()
            .map(|(key, on)| ((*key).to_owned(), *on))
            .collect(),
        ..PluginView::default()
    }
}

fn installed() -> Vec<PluginView> {
    vec![
        view("clear-urls", false, true, &[]),
        view("alerts", false, true, &[]),
        view("chat", true, true, &[("ReadAll", true), ("NoAds", true)]),
        view("own-copy", true, false, &[]),
        view("message-logger", false, true, &[]),
    ]
}

fn setup(plugins: &[(&str, bool, Value)]) -> Setup {
    Setup {
        kind: Kind::Vencord,
        plugins: plugins
            .iter()
            .map(|(name, on, settings)| {
                let settings = settings
                    .as_object()
                    .map_or_else(BTreeMap::new, |map| map.clone().into_iter().collect());
                ((*name).to_owned(), Plugin { on: *on, settings })
            })
            .collect(),
        auto_update: None,
        other_core: Vec::new(),
        themes: 0,
        quick_css: false,
        withheld: Vec::new(),
    }
}

fn run_with(setup: &Setup, specs: Option<&Specs>) -> Plan {
    let index = index();
    let plugins = installed();
    plan(
        setup,
        &Target {
            index: &index,
            plugins: &plugins,
            specs,
        },
    )
}

fn run(setup: &Setup) -> Plan {
    run_with(setup, None)
}

fn lines<'a>(plan: &'a Plan, title: &str) -> Vec<&'a str> {
    plan.report
        .iter()
        .filter(|section| section.title == title)
        .flat_map(|section| section.lines.iter().map(String::as_str))
        .collect()
}

fn change(plan: &Plan, toggle: &str) -> Option<bool> {
    plan.changes
        .iter()
        .find(|change| change.toggle.as_str() == toggle)
        .map(|change| change.on)
}

#[test]
fn vencord_off_turns_it_off() {
    let plan = run(&setup(&[
        ("ReadAll", false, json!({})),
        ("ClearURLs", false, json!({})),
    ]));
    assert_eq!(change(&plan, "ReadAll"), Some(false));
    assert_eq!(change(&plan, "ClearUrls"), Some(false));
    assert_eq!(lines(&plan, "Turned off"), ["Mark all read (ReadAll)"]);
}

#[test]
fn plumecord_only_toggles_stay_as_they_are() {
    let plan = run(&setup(&[("ReadAll", true, json!({}))]));
    assert_eq!(plan.changes.len(), 1);
}

#[test]
fn merged_names_turn_on_if_any_is_on() {
    let plan = run(&setup(&[
        ("BetterYouTubeEmbeds", false, json!({ "size": 2 })),
        ("FixYoutubeEmbeds", true, json!({})),
        ("YoutubeAdblock", true, json!({ "level": 3 })),
    ]));
    assert_eq!(change(&plan, "BetterYouTubeEmbeds"), Some(true));
    assert_eq!(
        lines(&plan, "Turned on"),
        ["Better YouTube embeds (FixYoutubeEmbeds, YoutubeAdblock)"]
    );
    let all = run(&setup(&[
        ("BetterYouTubeEmbeds", true, json!({})),
        ("FixYoutubeEmbeds", true, json!({})),
        ("YoutubeAdblock", true, json!({})),
    ]));
    assert_eq!(
        lines(&all, "Turned on"),
        ["Better YouTube embeds (FixYoutubeEmbeds, YoutubeAdblock)"]
    );
    let both = run(&setup(&[
        ("BetterYouTubeEmbeds", true, json!({})),
        ("YoutubeAdblock", true, json!({ "level": 3, "size": 2 })),
    ]));
    assert_eq!(
        lines(&both, "Settings not carried over"),
        [
            "YoutubeAdblock: merged into Better YouTube embeds, BetterYouTubeEmbeds's settings were used"
        ]
    );
    let one = run(&setup(&[
        ("BetterYouTubeEmbeds", false, json!({ "size": 2 })),
        ("YoutubeAdblock", true, json!({ "level": 3 })),
    ]));
    assert_eq!(one.settings["chat"]["level"], Chosen::Number(3.0));
    assert_eq!(lines(&one, "Settings not carried over"), [""; 0]);
}

#[test]
fn settings_follow_the_rules() {
    let specs: Specs = BTreeMap::from([(
        "clear-urls".to_owned(),
        BTreeMap::from([(
            "mode".to_owned(),
            SettingKind::Select(vec!["strict".to_owned()]),
        )]),
    )]);
    let setup = setup(&[(
        "ClearURLs",
        true,
        json!({ "keep": true, "mode": 0, "extra": "a", "other": 1 }),
    )]);
    let dry = run(&setup);
    assert_eq!(dry.settings["clear-urls"]["keep"], Chosen::Switch(true));
    assert_eq!(
        dry.settings["clear-urls"]["mode"],
        Chosen::Text("strict".to_owned())
    );
    assert_eq!(
        lines(&dry, "Settings not carried over"),
        [
            "ClearURLs, Extra: Phoenix has no such list",
            "ClearURLs: Plumecord has no setting for Other",
        ]
    );
    let live = run_with(&setup, Some(&specs));
    assert!(!live.settings["clear-urls"].contains_key("keep"));
    assert!(
        lines(&live, "Settings not carried over")
            .contains(&"ClearURLs: Plumecord has no setting for Keep and Other")
    );
}

#[test]
fn only_what_somebody_loses_is_listed() {
    let lost = |on, settings| {
        let plan = run(&setup(&[("ClearURLs", on, settings)]));
        lines(&plan, "Settings not carried over")
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let none: [&str; 0] = [];
    let untouched = json!({
        "extra": "", "speed": 2, "always": true, "newSwitch": false, "newList": []
    });
    assert_eq!(lost(true, untouched), none);
    let chosen = json!({
        "extra": "a", "speed": "slow", "always": false,
        "customEngineURL": "x", "useNitro": true
    });
    assert_eq!(
        lost(true, chosen.clone()),
        [
            "ClearURLs, Always: Phoenix always does this",
            "ClearURLs, Extra: Phoenix has no such list",
            "ClearURLs, Speed: Phoenix has one speed",
            "ClearURLs: Plumecord has no setting for Custom Engine URL and Use Nitro",
        ]
    );
    assert_eq!(lost(false, chosen), none);
}

#[test]
fn a_choice_can_turn_one_of_two_settings_off() {
    let carried = |value: Value| {
        let plan = run(&setup(&[("ClearURLs", true, json!({ "parts": value }))]));
        let lost = lines(&plan, "Settings not carried over").len();
        (plan.settings.get("clear-urls").cloned(), lost)
    };
    let off = |key: &str| BTreeMap::from([(key.to_owned(), Chosen::Switch(false))]);
    assert_eq!(carried(json!(1)), (Some(off("queries")), 0));
    assert_eq!(carried(json!(2)), (Some(off("paths")), 0));
    assert_eq!(carried(json!(0)), (None, 0));
    assert_eq!(carried(json!(3)), (None, 1));
}

#[test]
fn settings_inside_a_setting_follow_their_own_rules() {
    let sites = json!({
        "WEB": { "on": false, "name": "Web", "color": 3 },
        "APP": { "on": true },
        "TV": { "on": true }
    });
    let plan = run(&setup(&[(
        "ClearURLs",
        true,
        json!({ "sites": sites, "other": { "on": true } }),
    )]));
    let kept = &plan.settings["clear-urls"];
    assert_eq!(kept["webOn"], Chosen::Switch(false));
    assert_eq!(kept["webName"], Chosen::Text("Web".to_owned()));
    assert_eq!(kept.len(), 2);
    assert_eq!(
        lines(&plan, "Settings not carried over"),
        [
            "ClearURLs, Sites, APP, On: Phoenix cleans links in every app",
            "ClearURLs: Plumecord has no setting for Other, Sites, TV and Sites, WEB, Color",
        ]
    );
}

#[test]
fn keywords_outside_the_settings_file_are_told() {
    let on = run(&setup(&[("KeywordNotify", true, json!({}))]));
    assert_eq!(
        lines(&on, "Settings not carried over"),
        [
            "KeywordNotify: Equicord keeps your keywords in its browser database, which Plumecord doesn't read, so please add them again"
        ]
    );
    let off = run(&setup(&[("KeywordNotify", false, json!({}))]));
    assert_eq!(lines(&off, "Settings not carried over"), Vec::<&str>::new());
}

#[test]
fn account_risk_waits_for_confirmation() {
    let plan = run(&setup(&[("PaidThemes", true, json!({}))]));
    assert_eq!(change(&plan, "PaidThemes"), None);
    assert_eq!(plan.confirm.len(), 1);
    assert!(plan.confirm[0].on);
    assert_eq!(lines(&plan, "Needs your confirmation"), ["Paid themes"]);
    assert_eq!(lines(&plan, "Turned on"), [""; 0]);

    let off = run(&setup(&[("PaidThemes", false, json!({}))]));
    assert_eq!(change(&off, "PaidThemes"), Some(false));
    assert_eq!(off.confirm, []);
}

#[test]
fn asking_toggle_waits_for_confirmation() {
    let plan = run(&setup(&[("NoQuestions", true, json!({}))]));
    assert_eq!(change(&plan, "NoQuestions"), None);
    assert!(plan.confirm[0].on);
    assert_eq!(lines(&plan, "Needs your confirmation"), ["No questions"]);
    assert_eq!(lines(&plan, "Turned on"), [""; 0]);
}

#[test]
fn planned_toggle_goes_to_pending_with_settings() {
    let plan = run(&setup(&[(
        "Translate",
        true,
        json!({ "service": "google" }),
    )]));
    assert_eq!(plan.pending.source, Some(Kind::Vencord));
    assert_eq!(
        plan.pending.plugins["Translate"].settings["service"],
        json!("google")
    );
    assert!(plan.pending.plugins["Translate"].on);
    assert_eq!(lines(&plan, "Not here yet"), ["Translate"]);
    let text = render(&plan.report);
    assert!(
        text.contains("Not here yet\nIf one of them comes, Plumecord asks you\n\n- Translate\n"),
        "{text}"
    );
    assert_eq!(lines(&plan, "Not in Plumecord"), [""; 0]);
}

#[test]
fn unknown_plugin_is_listed() {
    let plan = run(&setup(&[
        ("SomethingNew", true, json!({})),
        ("SomethingOff", false, json!({})),
    ]));
    assert_eq!(lines(&plan, "Not in Plumecord"), ["SomethingNew"]);
}

#[test]
fn internals_are_counted_not_listed() {
    let plan = run(&setup(&[
        ("CommandsAPI", true, json!({})),
        ("Settings", true, json!({ "settingsLocation": "top" })),
        ("BlockPhoenix", true, json!({})),
        ("NoticesAPI", false, json!({})),
    ]));
    assert_eq!(
        lines(&plan, "Not in Plumecord"),
        ["3 parts Vencord needs for itself"]
    );
}

#[test]
fn blocked_toggle_is_left_alone() {
    let plan = run(&setup(&[
        ("OwnCopy", false, json!({ "a": 1 })),
        ("Gone", true, json!({})),
    ]));
    assert_eq!(change(&plan, "OwnCopy"), None);
    assert_eq!(change(&plan, "Gone"), None);
    assert!(plan.settings.is_empty());
    assert_eq!(
        lines(&plan, "Left as they are"),
        [
            "Own copy: Replaced by your own copy, see Plugins",
            "Gone plugin (Gone): not installed",
        ]
    );
    assert_eq!(lines(&plan, "Settings not carried over"), [""; 0]);
}

#[test]
fn withheld_secret_is_reported_by_name() {
    let mut setup = setup(&[
        ("Translate", true, json!({})),
        ("ReadAll", false, json!({})),
    ]);
    setup.withheld = vec![
        Withheld {
            plugin: Some("Translate".to_owned()),
            key: "deeplApiKey".to_owned(),
        },
        Withheld {
            plugin: Some("ReadAll".to_owned()),
            key: "apiKey".to_owned(),
        },
        Withheld {
            plugin: None,
            key: "themeLinks".to_owned(),
        },
    ];
    let plan = run(&setup);
    assert_eq!(
        lines(&plan, "Settings not carried over"),
        [
            "Translate, Deepl Api Key: Not copied, please enter it again. Until then Translate uses Google",
            "themeLinks: Not copied, it looks like a password or key",
        ]
    );
}

#[test]
fn auto_update_is_never_touched() {
    let mut setup = setup(&[]);
    setup.auto_update = Some(false);
    setup.other_core = vec!["no window frame", "transparent window"];
    let plan = run(&setup);
    assert!(plan.changes.is_empty() && plan.confirm.is_empty() && plan.settings.is_empty());
    assert_eq!(
        lines(&plan, "Vencord settings"),
        [
            "Automatic updates stay as they are in Plumecord, you can turn them off under Updates",
            "Not taken over: no window frame, transparent window",
        ]
    );
    setup.auto_update = Some(true);
    setup.other_core.clear();
    assert_eq!(run(&setup).report, []);
}

#[test]
fn enhanced_alone_turns_on_the_logger() {
    let plan = run(&setup(&[("MessageLoggerEnhanced", true, json!({}))]));
    assert_eq!(change(&plan, "MessageLogger"), Some(true));
    assert_eq!(change(&plan, "MessageLoggerEnhanced"), Some(true));
    assert_eq!(
        lines(&plan, "Turned on"),
        [
            "Keep deleted messages (MessageLoggerEnhanced)",
            "Message log window (MessageLoggerEnhanced)",
        ]
    );
    let off = run(&setup(&[
        ("MessageLogger", false, json!({})),
        ("MessageLoggerEnhanced", false, json!({})),
    ]));
    assert_eq!(change(&off, "MessageLogger"), Some(false));
}

#[test]
fn report_renders_sections_in_order() {
    let mut setup = setup(&[
        ("ReadAll", true, json!({})),
        ("PaidThemes", true, json!({})),
    ]);
    setup.themes = 1;
    setup.quick_css = true;
    assert_eq!(
        render(&run(&setup).report),
        "## Needs your confirmation\n- Paid themes\n\n## Turned on\n- Mark all read (ReadAll)\n\n## Themes\n- Vencord themes aren't supported, pick a Plumecord theme\n- QuickCSS is not imported\n"
    );
}

#[test]
fn native_plugin_is_listed_as_built_in() {
    let alias = run(&setup(&[("Zoomify", true, json!({}))]));
    assert!(lines(&alias, "Built into Discord")[0].starts_with("Image zoom (Zoomify): "));

    let off = run(&setup(&[("ImageZoom", false, json!({ "zoom": 2 }))]));
    assert_eq!(off.report, []);
    assert_eq!(off.changes, []);
}

#[test]
fn a_setting_can_turn_on_another_toggle() {
    let settings = |watch| json!({ "watch": watch, "every": 30 });
    let on = run(&setup(&[("Devices", true, settings(true))]));
    assert_eq!(change(&on, "Devices"), Some(true));
    assert_eq!(change(&on, "Alerts"), Some(true));
    assert_eq!(on.settings["alerts"]["interval"], Chosen::Number(30.0));
    assert_eq!(lines(&on, "Turned on"), ["Devices", "Alerts (Devices)"]);
    assert_eq!(lines(&on, "Settings not carried over"), [] as [&str; 0]);

    let quiet = run(&setup(&[("Devices", true, settings(false))]));
    assert_eq!(change(&quiet, "Alerts"), None);
    let off = run(&setup(&[("Devices", false, settings(true))]));
    assert_eq!(change(&off, "Alerts"), None);
}
