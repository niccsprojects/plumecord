mod common;

use std::collections::BTreeMap;

use common::{index, installed, module, plugin};
use plumecord_manifest::{Grant, Risk};
use plumecord_settings_ui::model::{
    ACCOUNT_RISK_WARNING, Call, PluginView, Snapshot, Target, ToggleRow, ToggleState, all_off,
    calls, cards, joined, not_working, page, third_party, turned_on, version_line,
};

fn row<'a>(rows: &'a [ToggleRow], id: &str) -> &'a ToggleRow {
    rows.iter().find(|row| row.id == id).unwrap()
}

fn rows(plugins: &[PluginView], module: &str) -> Vec<ToggleRow> {
    let index = index();
    page(
        &Snapshot {
            index: &index,
            plugins,
        },
        module,
        "",
    )
    .unwrap()
}

fn replace(mut plugins: Vec<PluginView>, view: PluginView) -> Vec<PluginView> {
    plugins.retain(|plugin| plugin.name != view.name);
    plugins.push(view);
    plugins
}

#[test]
fn cards_count_on_and_total() {
    let (index, plugins) = (index(), installed());
    let cards = cards(
        &Snapshot {
            index: &index,
            plugins: &plugins,
        },
        "",
    );
    let counts: Vec<_> = cards
        .iter()
        .map(|card| (card.id.as_str(), card.on, card.unavailable))
        .collect();
    assert_eq!(
        counts,
        [("message-actions", 1, 0), ("privacy-shield", 1, 0)]
    );
    assert_eq!(cards[1].name, "Privacy Shield");
    assert_eq!(cards[1].summary, "Blocks tracking and analytics");
}

#[test]
fn lists_name_features_by_their_titles() {
    let index = index();
    let mut actions = module(
        "message-actions",
        true,
        &[("QuickReply", true), ("ReadAll", true)],
    );
    actions
        .unavailable
        .insert("ReadAll".to_owned(), "gif_picker".to_owned());
    let plugins = replace(installed(), actions);
    let snapshot = Snapshot {
        index: &index,
        plugins: &plugins,
    };
    assert_eq!(
        turned_on(&snapshot),
        ["Quick reply", "Block Discord analytics"]
    );
    assert_eq!(not_working(&snapshot), ["Mark all read"]);
}

#[test]
fn planned_toggles_are_hidden() {
    let ids: Vec<_> = rows(&installed(), "privacy-shield")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, ["NoTelemetry", "ClearUrls"]);
}

#[test]
fn failed_plugin_shows_unavailable_with_reason() {
    let failed = PluginView {
        error: Some("hook missing".to_owned()),
        ..plugin("no-telemetry", true, &[Grant::DiscordWrite])
    };
    let rows = rows(&replace(installed(), failed), "privacy-shield");
    assert_eq!(
        row(&rows, "NoTelemetry").state,
        ToggleState::Unavailable("hook missing".to_owned())
    );
    assert!(row(&rows, "NoTelemetry").enabled);
    assert_eq!(row(&rows, "ClearUrls").state, ToggleState::Off);
    assert!(!row(&rows, "ClearUrls").enabled);
}

#[test]
fn module_switch_reads_unavailable_from_status() {
    let reported = PluginView {
        unavailable: BTreeMap::from([("QuickReply".to_owned(), "Discord changed".to_owned())]),
        ..module("message-actions", true, &[("QuickReply", true)])
    };
    let plugins = replace(installed(), reported);
    let rows = rows(&plugins, "message-actions");
    assert_eq!(
        row(&rows, "QuickReply").state,
        ToggleState::Unavailable("Discord changed".to_owned())
    );
    assert_eq!(row(&rows, "PaidThemes").state, ToggleState::Off);
    assert_eq!(row(&rows, "ReadAll").state, ToggleState::On);
    let index = index();
    let cards = cards(
        &Snapshot {
            index: &index,
            plugins: &plugins,
        },
        "",
    );
    assert_eq!((cards[0].on, cards[0].unavailable), (1, 1));
}

#[test]
fn plugin_with_wider_grants_is_blocked() {
    let wider = plugin(
        "clear-urls",
        true,
        &[Grant::Rewrite, Grant::Messages, Grant::Http],
    );
    let plugins = replace(installed(), wider);
    let rows = rows(&plugins, "privacy-shield");
    assert_eq!(
        row(&rows, "ClearUrls").state,
        ToggleState::Blocked("Needs review after an engine update".to_owned())
    );
    assert!(row(&rows, "ClearUrls").enabled);
    let index = index();
    let cards = cards(
        &Snapshot {
            index: &index,
            plugins: &plugins,
        },
        "",
    );
    assert_eq!((cards[1].on, cards[1].unavailable), (1, 1));
}

#[test]
fn plugin_with_fewer_grants_is_fine() {
    let plugins = replace(installed(), plugin("clear-urls", true, &[]));
    assert_eq!(
        row(&rows(&plugins, "privacy-shield"), "ClearUrls").state,
        ToggleState::On
    );
}

#[test]
fn absent_plugin_is_missing() {
    let plugins: Vec<_> = installed()
        .into_iter()
        .filter(|plugin| plugin.name == "no-telemetry")
        .collect();
    let shield = rows(&plugins, "privacy-shield");
    assert_eq!(row(&shield, "NoTelemetry").state, ToggleState::On);
    assert_eq!(row(&shield, "ClearUrls").state, ToggleState::Missing);
    assert!(
        rows(&plugins, "message-actions")
            .iter()
            .all(|row| row.state == ToggleState::Missing)
    );
}

#[test]
fn asking_toggle_asks_with_its_own_text() {
    let mut index = index();
    let toggle = index
        .modules
        .iter_mut()
        .flat_map(|module| &mut module.toggles)
        .find(|toggle| toggle.id.as_str() == "QuickReply")
        .unwrap();
    toggle.confirm = Some("Replies go out at once".to_owned());
    let plugins = installed();
    let snapshot = Snapshot {
        index: &index,
        plugins: &plugins,
    };
    let rows = page(&snapshot, "message-actions", "").unwrap();
    let quick = row(&rows, "QuickReply");
    assert_eq!(quick.confirm.as_deref(), Some("Replies go out at once"));
    assert!(!quick.risks.contains(&Risk::AccountRisk));
}

#[test]
fn account_risk_toggle_asks_before_turning_on() {
    let rows = rows(&installed(), "message-actions");
    assert_eq!(
        row(&rows, "PaidThemes").confirm.as_deref(),
        Some(ACCOUNT_RISK_WARNING)
    );
    assert_eq!(row(&rows, "QuickReply").confirm, None);
    assert_eq!(
        row(&rows, "PaidThemes").target,
        Target::ModuleSwitch {
            plugin: "message-actions".to_owned(),
            key: "PaidThemes".to_owned()
        }
    );
}

#[test]
fn credit_names_upstream_authors() {
    let actions = rows(&installed(), "message-actions");
    assert_eq!(
        row(&actions, "QuickReply").credit.as_deref(),
        Some("From QuickReply (Equicord)")
    );
}

fn switch(key: &str) -> Target {
    Target::ModuleSwitch {
        plugin: "message-actions".to_owned(),
        key: key.to_owned(),
    }
}

fn calls_with(plugins: &[PluginView], target: &Target, on: bool) -> Vec<Call> {
    let index = index();
    calls(
        &Snapshot {
            index: &index,
            plugins,
        },
        target,
        on,
    )
}

#[test]
fn first_switch_turns_the_module_on() {
    let plugins = replace(installed(), module("message-actions", false, &[]));
    assert_eq!(
        calls_with(&plugins, &switch("PaidThemes"), true),
        [
            Call::SetSwitch {
                plugin: "message-actions".to_owned(),
                key: "ReadAll".to_owned(),
                on: false
            },
            Call::SetEnabled {
                plugin: "message-actions".to_owned(),
                on: true
            },
            Call::SetSwitch {
                plugin: "message-actions".to_owned(),
                key: "PaidThemes".to_owned(),
                on: true
            },
        ]
    );
    assert_eq!(
        calls_with(&installed(), &switch("PaidThemes"), true),
        [Call::SetSwitch {
            plugin: "message-actions".to_owned(),
            key: "PaidThemes".to_owned(),
            on: true
        }]
    );
}

#[test]
fn last_switch_off_turns_the_module_off() {
    assert_eq!(
        calls_with(&installed(), &switch("QuickReply"), false),
        [
            Call::SetSwitch {
                plugin: "message-actions".to_owned(),
                key: "QuickReply".to_owned(),
                on: false
            },
            Call::SetEnabled {
                plugin: "message-actions".to_owned(),
                on: false
            },
        ]
    );
    let default_on = replace(
        installed(),
        module("message-actions", true, &[("QuickReply", true)]),
    );
    assert_eq!(
        calls_with(&default_on, &switch("QuickReply"), false),
        [Call::SetSwitch {
            plugin: "message-actions".to_owned(),
            key: "QuickReply".to_owned(),
            on: false
        }]
    );
}

#[test]
fn plugin_target_is_one_call() {
    assert_eq!(
        calls_with(&installed(), &Target::Plugin("clear-urls".to_owned()), true),
        [Call::SetEnabled {
            plugin: "clear-urls".to_owned(),
            on: true
        }]
    );
}

#[test]
fn third_party_lists_only_unmapped_plugins() {
    let mut plugins = installed();
    plugins.push(PluginView {
        bundled: false,
        ..plugin("translate-more", true, &[Grant::Http])
    });
    plugins.push(plugin("privacy-shield", false, &[]));
    plugins.push(PluginView {
        bundled: false,
        ..plugin("message-actions-fork", false, &[])
    });
    plugins.push(PluginView {
        bundled: false,
        name: "message-actions".to_owned(),
        ..plugin("ignored", false, &[])
    });
    let index = index();
    let listed: Vec<_> = third_party(&Snapshot {
        index: &index,
        plugins: &plugins,
    })
    .into_iter()
    .map(|plugin| plugin.name.as_str())
    .collect();
    assert_eq!(
        listed,
        ["translate-more", "message-actions-fork", "message-actions"]
    );
}

fn own_copy(name: &str, on: bool) -> PluginView {
    PluginView {
        bundled: false,
        settings: ["theme".to_owned()].into(),
        ..plugin(name, on, &[Grant::DiscordWrite])
    }
}

#[test]
fn replaced_bundled_plugin_is_listed_as_the_users_copy() {
    let plugins = replace(installed(), own_copy("no-telemetry", true));
    let index = index();
    let snapshot = Snapshot {
        index: &index,
        plugins: &plugins,
    };
    let listed: Vec<_> = third_party(&snapshot)
        .into_iter()
        .map(|plugin| plugin.name.as_str())
        .collect();
    assert_eq!(listed, ["no-telemetry"]);

    let rows = rows(&plugins, "privacy-shield");
    let replaced = row(&rows, "NoTelemetry");
    assert_eq!(
        replaced.state,
        ToggleState::Blocked("Replaced by your own copy, see Plugins".to_owned())
    );
    assert!(!replaced.enabled && replaced.settings.is_empty());
    assert_eq!(row(&rows, "ClearUrls").state, ToggleState::Off);
    let cards = cards(&snapshot, "");
    assert_eq!((cards[1].on, cards[1].unavailable), (0, 1));
}

#[test]
fn replaced_module_blocks_its_switches() {
    let copy = PluginView {
        bundled: false,
        ..module("message-actions", true, &[("QuickReply", true)])
    };
    let rows = rows(&replace(installed(), copy), "message-actions");
    for id in ["QuickReply", "PaidThemes", "ReadAll"] {
        assert!(
            matches!(row(&rows, id).state, ToggleState::Blocked(_)),
            "{id}"
        );
        assert!(!row(&rows, id).enabled, "{id}");
    }
}

#[test]
fn module_rows_prefer_the_bundled_entry() {
    for copy_first in [true, false] {
        let mut plugins = installed();
        let at = if copy_first { 0 } else { plugins.len() };
        plugins.insert(at, own_copy("no-telemetry", false));
        let rows = rows(&plugins, "privacy-shield");
        assert_eq!(row(&rows, "NoTelemetry").state, ToggleState::On);
        assert!(row(&rows, "NoTelemetry").enabled);
        let index = index();
        let listed = third_party(&Snapshot {
            index: &index,
            plugins: &plugins,
        });
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].bundled);
    }
}

#[test]
fn row_keeps_its_description_and_about_apart() {
    let rows = rows(&installed(), "privacy-shield");
    let row = row(&rows, "NoTelemetry");
    assert_eq!(row.description, "Stops analytics events");
    assert_eq!(row.about, "Nothing on screen, from the moment it is on");
}

#[test]
fn row_info_lists_risks_then_credit() {
    let rows = rows(&installed(), "privacy-shield");
    assert_eq!(
        row(&rows, "NoTelemetry").info(),
        "Sends requests \u{b7} From NoTrack by Vendicated, Sqaaakoi (Vencord)"
    );
    assert_eq!(row(&rows, "ClearUrls").info(), "Reads data");
}

#[test]
fn version_line_never_ends_in_an_empty_by() {
    assert_eq!(
        version_line(Some("0.3.0"), Some("amaanq")),
        "Version 0.3.0 by amaanq"
    );
    assert_eq!(version_line(Some("0.1.0"), Some(" ")), "Version 0.1.0");
    assert_eq!(version_line(Some("0.1.0"), None), "Version 0.1.0");
    assert_eq!(version_line(None, Some("amaanq")), "By amaanq");
    assert_eq!(version_line(Some(""), Some("")), "");
    assert_eq!(
        joined(&["", "Version 0.1.0", " ", "Reads data"]),
        "Version 0.1.0 \u{b7} Reads data"
    );
}

#[test]
fn a_setting_shows_only_with_the_toggles_that_name_it() {
    let view = module(
        "message-actions",
        true,
        &[("QuickReply", true), ("ReadAll", false)],
    );
    let mut index = index();
    let module = index
        .modules
        .iter_mut()
        .find(|module| module.id.as_str() == "message-actions")
        .unwrap();
    module.toggles[0].settings = vec!["prefix".to_owned()];
    let plugins = [PluginView {
        settings: ["prefix".to_owned(), "shared".to_owned()].into(),
        ..view
    }];
    let snapshot = Snapshot {
        index: &index,
        plugins: &plugins,
    };
    let rows = page(&snapshot, "message-actions", "").unwrap();
    let keys = |id: &str| {
        row(&rows, id)
            .settings
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
    };
    assert_eq!(keys("QuickReply"), ["prefix", "shared"]);
    assert_eq!(keys("ReadAll"), ["shared"]);
}

#[test]
fn turning_everything_off_leaves_no_switch_on() {
    let index = index();
    let mut plugins = installed();
    plugins.push(own_copy("from-a-friend", true));
    plugins.push(own_copy("asleep", false));
    let off = |plugin: &str| Call::SetEnabled {
        plugin: plugin.to_owned(),
        on: false,
    };
    assert_eq!(
        all_off(&Snapshot {
            index: &index,
            plugins: &plugins,
        }),
        [
            off("no-telemetry"),
            Call::SetSwitch {
                plugin: "message-actions".to_owned(),
                key: "QuickReply".to_owned(),
                on: false,
            },
            off("message-actions"),
            off("from-a-friend"),
        ]
    );
}
