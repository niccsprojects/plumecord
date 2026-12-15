use std::fs;
use std::path::{Path, PathBuf};

use plumecord_import::{Kind, Setup, Target, bundled_off, parse, plan, reason, render};
use plumecord_manifest::{EXCLUDED, Index, Status, build_index};
use serde_json::Value;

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

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn every_plugin() -> Setup {
    parse(
        Kind::Vencord,
        Path::new("themes"),
        &fs::read(fixtures().join("every-plugin.json")).unwrap(),
    )
    .unwrap()
}

#[test]
fn every_setting_has_a_rule() {
    let index = repo_index();
    let setup = every_plugin();
    let missing: Vec<String> = setup
        .plugins
        .iter()
        .filter_map(|(name, plugin)| {
            let (_, toggle) = index.toggle_for_vencord(name)?;
            (toggle.status == Status::Shipped).then(|| {
                plugin
                    .settings
                    .keys()
                    .filter(|key| {
                        toggle
                            .import
                            .get(name)
                            .is_none_or(|rules| !rules.contains_key(*key))
                    })
                    .map(|key| format!("{name} {key}"))
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect();
    assert!(missing.is_empty(), "no rule for {missing:?}");
}

#[test]
fn every_plugin_report_matches() {
    let fixtures = fixtures();
    let setup = every_plugin();
    let index = repo_index();
    let plugins = bundled_off(&index);
    let report = render(
        &plan(
            &setup,
            &Target {
                index: &index,
                plugins: &plugins,
                specs: None,
            },
        )
        .report,
    );
    let golden = fixtures.join("every-plugin.report");
    if std::env::var_os("PLUMECORD_BLESS").is_some() {
        fs::write(&golden, &report).unwrap();
        return;
    }
    let expected = fs::read_to_string(&golden).unwrap().replace("\r\n", "\n");
    assert_eq!(
        report, expected,
        "the report changed, rerun with PLUMECORD_BLESS=1 and read the diff"
    );
}

#[test]
fn every_exclusion_has_a_reason() {
    let missing: Vec<&str> = EXCLUDED
        .iter()
        .copied()
        .filter(|name| reason(name).is_none())
        .collect();
    assert!(missing.is_empty(), "no reason for {missing:?}");
}

#[test]
fn every_dropped_name_has_a_reason_or_a_toggle() {
    let map: Value = serde_json::from_str(
        &fs::read_to_string(root().join("crates/xtask/modules.json")).unwrap(),
    )
    .unwrap();
    let index = repo_index();
    let homeless: Vec<&str> = map["dropped"]
        .as_object()
        .unwrap()
        .keys()
        .flat_map(|names| names.split(',').map(str::trim))
        .filter(|name| reason(name).is_none() && index.toggle_for_vencord(name).is_none())
        .collect();
    assert!(homeless.is_empty(), "no reason or toggle for {homeless:?}");
}
