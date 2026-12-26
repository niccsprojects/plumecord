use std::fs;
use std::path::{Path, PathBuf};

use plumecord_manifest::{Backend, Index, build_index};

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
