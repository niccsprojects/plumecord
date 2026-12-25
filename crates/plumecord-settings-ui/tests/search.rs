mod common;

use common::{index, installed};
use plumecord_settings_ui::model::{Snapshot, cards, page};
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
