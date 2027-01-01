use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use plumecord_manifest::{Module, Status};
use plumecord_settings_ui::groups::GROUPS;
use plumecord_settings_ui::model::TRY_FIRST;
use plumecord_settings_ui::places::PLACES;

fn modules() -> Vec<Module> {
    fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path().join("module.toml"))
        .filter(|path| path.is_file())
        .map(|path| plumecord_manifest::parse(&fs::read_to_string(path).unwrap()).unwrap())
        .collect()
}

#[test]
fn the_program_only_names_features_and_groups_that_ship() {
    let modules = modules();
    let shipped: BTreeSet<&str> = modules
        .iter()
        .flat_map(|module| &module.toggles)
        .filter(|toggle| toggle.status == Status::Shipped)
        .map(|toggle| toggle.id.as_str())
        .collect();
    let placed = PLACES.iter().map(|(id, _)| *id);
    for id in TRY_FIRST.into_iter().chain(placed) {
        assert!(shipped.contains(id), "{id}");
    }
    let groups: BTreeSet<&str> = modules.iter().map(|module| module.id.as_str()).collect();
    assert_eq!(groups, GROUPS.iter().map(|(id, _)| *id).collect());
}
