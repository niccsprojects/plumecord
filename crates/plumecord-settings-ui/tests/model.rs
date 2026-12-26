mod common;

use common::{index, installed, plugin};
use plumecord_manifest::Grant;
use plumecord_settings_ui::model::{
    ACCOUNT_RISK_WARNING, Call, PluginView, Snapshot, Target, ToggleRow, ToggleState, all_off,
    cards, page,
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

fn own_copy(name: &str, on: bool) -> PluginView {
    PluginView {
        bundled: false,
        settings: ["theme".to_owned()].into(),
        ..plugin(name, on, &[Grant::DiscordWrite])
    }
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
