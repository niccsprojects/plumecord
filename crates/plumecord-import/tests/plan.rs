use std::collections::BTreeMap;

use plumecord_import::{Chosen, Kind, Plan, Plugin, SettingKind, Setup, Specs, Target, plan};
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
