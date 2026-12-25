mod common;

use std::collections::BTreeSet;

use common::{index, installed, module};
use plumecord_settings_ui::model::{Filter, PluginView, Snapshot, cards, count, found, page};
use plumecord_settings_ui::search::matches;

fn card_ids(query: &str) -> Vec<String> {
    let (index, plugins) = (index(), installed());
    cards(
        &Snapshot {
            index: &index,
            plugins: &plugins,
        },
        query,
    )
    .into_iter()
    .map(|card| card.id)
    .collect()
}

fn row_ids(module: &str, query: &str) -> Option<Vec<String>> {
    let (index, plugins) = (index(), installed());
    page(
        &Snapshot {
            index: &index,
            plugins: &plugins,
        },
        module,
        query,
    )
    .map(|rows| rows.into_iter().map(|row| row.id).collect())
}

#[test]
fn search_finds_module_by_upstream_plugin_name() {
    assert_eq!(card_ids("notrack"), ["privacy-shield"]);
    assert_eq!(
        row_ids("privacy-shield", "notrack").unwrap(),
        ["NoTelemetry"]
    );
    assert_eq!(card_ids("blockkrisp"), Vec::<String>::new());
}

#[test]
fn search_ignores_case_dashes_and_word_order() {
    assert_eq!(card_ids("urls clear"), ["privacy-shield"]);
    assert_eq!(
        row_ids("privacy-shield", "URLS Clear").unwrap(),
        ["ClearUrls"]
    );
    assert_eq!(card_ids("quickreply"), ["message-actions"]);
    assert_eq!(card_ids("urls quick"), Vec::<String>::new());
    assert!(matches("no_telemetry", &["no-telemetry"]));
    assert!(matches(
        "Shield privacy",
        &["Privacy Shield", "Blocks tracking"]
    ));
    assert!(!matches("shield cookies", &["Privacy Shield"]));
}

#[test]
fn search_finds_a_feature_by_what_it_does() {
    assert_eq!(card_ids("one click"), ["message-actions"]);
    assert_eq!(
        row_ids("privacy-shield", "tracking parameters").unwrap(),
        ["ClearUrls"]
    );
}

#[test]
fn empty_query_matches_everything() {
    assert!(matches("", &[]));
    assert!(matches("   ", &["anything"]));
    assert_eq!(card_ids(""), ["message-actions", "privacy-shield"]);
    assert_eq!(row_ids("message-actions", "").unwrap().len(), 3);
    assert_eq!(row_ids("message-actions", "shield").unwrap().len(), 0);
    assert_eq!(row_ids("privacy-shield", "shield").unwrap().len(), 2);
    assert!(row_ids("nope", "").is_none());
}

fn found_ids(
    plugins: &[PluginView],
    query: &str,
    filter: Filter,
    new: &[&str],
    kept: &[&str],
) -> Vec<String> {
    let index = index();
    let set = |ids: &[&str]| {
        ids.iter()
            .map(|id| (*id).to_owned())
            .collect::<BTreeSet<_>>()
    };
    found(
        &Snapshot {
            index: &index,
            plugins,
        },
        query,
        filter,
        &set(new),
        &set(kept),
    )
    .into_iter()
    .map(|found| format!("{}/{}", found.module, found.row.id))
    .collect()
}

#[test]
fn results_are_features_with_the_best_match_first() {
    let plugins = installed();
    let all = |query| found_ids(&plugins, query, Filter::All, &[], &[]);
    assert_eq!(
        all("analytics"),
        ["privacy-shield/NoTelemetry", "privacy-shield/ClearUrls"],
        "its title says it, the other only shares the page"
    );
    assert_eq!(all("notrack"), ["privacy-shield/NoTelemetry"]);
    assert_eq!(all("one click"), ["message-actions/QuickReply"]);
    assert_eq!(all("krisp"), Vec::<String>::new());
    assert_eq!(all("").len(), 5);
}

#[test]
fn filters_show_what_is_on_new_or_not_working() {
    let mut actions = module(
        "message-actions",
        true,
        &[("QuickReply", true), ("ReadAll", true)],
    );
    actions
        .unavailable
        .insert("ReadAll".to_owned(), "hook missing".to_owned());
    let mut plugins = installed();
    plugins.pop();
    plugins.push(actions);
    let ids = |filter| found_ids(&plugins, "", filter, &["ClearUrls"], &[]);
    let on = ["message-actions/QuickReply", "privacy-shield/NoTelemetry"];
    assert_eq!(ids(Filter::On), on);
    assert_eq!(ids(Filter::New), ["privacy-shield/ClearUrls"]);
    assert_eq!(ids(Filter::NotWorking), ["message-actions/ReadAll"]);
    assert_eq!(
        found_ids(&plugins, "reply", Filter::On, &[], &[]),
        ["message-actions/QuickReply"]
    );
    let index = index();
    let snapshot = Snapshot {
        index: &index,
        plugins: &plugins,
    };
    let new = BTreeSet::from(["ClearUrls".to_owned()]);
    assert_eq!(
        [Filter::All, Filter::On, Filter::New, Filter::NotWorking]
            .map(|filter| count(&snapshot, filter, &new)),
        [5, 2, 1, 1]
    );
}

#[test]
fn a_row_turned_off_in_a_filter_stays_until_the_filter_changes() {
    let kept = ["NoTelemetry", "ClearUrls"];
    assert_eq!(
        found_ids(&installed(), "", Filter::On, &[], &kept),
        [
            "message-actions/QuickReply",
            "privacy-shield/NoTelemetry",
            "privacy-shield/ClearUrls"
        ]
    );
}
