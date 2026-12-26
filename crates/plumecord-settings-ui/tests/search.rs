mod common;

use common::{index, installed};
use plumecord_settings_ui::model::{Snapshot, cards, page};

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
