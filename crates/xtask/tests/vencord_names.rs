use std::fs;
use std::path::Path;

use plumecord_manifest::{Index, build_index, is_excluded, parse};
use serde_json::Value;

const MERGED: &str = "merged upstream into ";

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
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
            parse(&fs::read_to_string(path).unwrap())
                .unwrap_or_else(|err| panic!("{}: {err}", path.display()))
        })
        .collect();
    build_index(modules).unwrap()
}

fn module_map() -> Value {
    serde_json::from_str(&fs::read_to_string(root().join("crates/xtask/modules.json")).unwrap())
        .unwrap()
}

fn strings<'a>(values: &'a Value, key: &'a str) -> impl Iterator<Item = &'a str> {
    values
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(move |entry| entry[key].as_str())
}

fn merge_target(why: &str) -> Option<&str> {
    let rest = &why[why.find(MERGED)? + MERGED.len()..];
    rest.split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .filter(|name| !name.is_empty())
}

#[test]
fn every_map_plugin_has_a_home() {
    let map = module_map();
    let index = repo_index();
    let merged = map["dropped"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, why)| merge_target(why.as_str().unwrap_or_default()).is_some())
        .flat_map(|(names, _)| names.split(',').map(str::trim));
    let mut homeless: Vec<&str> = map["modules"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|module| strings(&module["plugins"], "name"))
        .chain(strings(&map["sunbirdUpgrades"], "vencordName"))
        .chain(merged)
        .filter(|name| index.toggle_for_vencord(name).is_none() && !is_excluded(name))
        .collect();
    homeless.sort_unstable();
    homeless.dedup();
    assert!(
        homeless.is_empty(),
        "Vencord names without a toggle: {}",
        homeless.join(", ")
    );
}

#[test]
fn merged_names_land_on_their_target() {
    let map = module_map();
    let index = repo_index();
    for (names, why) in map["dropped"].as_object().unwrap() {
        let Some(target) = merge_target(why.as_str().unwrap_or_default()) else {
            continue;
        };
        let home = index
            .toggle_for_vencord(target)
            .map(|(_, toggle)| &toggle.id);
        for name in names.split(',').map(str::trim) {
            assert_eq!(
                index.toggle_for_vencord(name).map(|(_, toggle)| &toggle.id),
                home,
                "{name} should land on {target}"
            );
        }
    }
}
