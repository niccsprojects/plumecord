use std::fmt::Write;

use plumecord_manifest::{Index, ManifestError, Module, build_index, parse};

fn module(id: &str, toggles: &[(&str, Option<&str>)]) -> Module {
    let mut text = format!(
        "id = \"{id}\"\nname = \"{id}\"\nsummary = \"About {id}\"\ntier = \"P1\"\n\
         version = \"1.0.0\"\nauthors = []\n"
    );
    for (toggle, plugin) in toggles {
        let _ = write!(
            text,
            "\n[[toggle]]\nid = \"{toggle}\"\ntitle = \"T\"\ndescription = \"A toggle used in tests.\"\n\
             shows = \"Nowhere, it only exists in tests.\"\n\
             risk = [\"cosmetic\"]\ndefault = false\nstatus = \"shipped\"\n"
        );
        if let Some(plugin) = plugin {
            let _ = writeln!(
                text,
                "backend = {{ sunbird-plugin = {{ name = \"{plugin}\" }} }}"
            );
        }
    }
    parse(&text).unwrap()
}

fn sample() -> Index {
    build_index(vec![
        module(
            "privacy-shield",
            &[("NoRPC", None), ("NoTrack", Some("no-telemetry"))],
        ),
        module("declutter", &[("NoF1", None)]),
    ])
    .unwrap()
}

#[test]
fn index_is_sorted_by_module_id() {
    let index = sample();
    assert_eq!(index.schema, 1);
    let ids: Vec<_> = index
        .modules
        .iter()
        .map(|module| module.id.as_str())
        .collect();
    assert_eq!(ids, ["declutter", "privacy-shield"]);
}

#[test]
fn index_rejects_duplicate_module() {
    assert_eq!(
        build_index(vec![
            module("a", &[("A", None)]),
            module("a", &[("B", None)])
        ]),
        Err(ManifestError::DuplicateModule("a".into()))
    );
}

#[test]
fn index_rejects_toggle_id_in_two_modules() {
    assert_eq!(
        build_index(vec![
            module("a", &[("Same", None)]),
            module("b", &[("Same", None)])
        ]),
        Err(ManifestError::DuplicateToggle("Same".into()))
    );
}

#[test]
fn index_rejects_plugin_backing_two_toggles() {
    assert_eq!(
        build_index(vec![
            module("a", &[("One", Some("no-telemetry"))]),
            module("b", &[("Two", Some("no-telemetry"))]),
        ]),
        Err(ManifestError::PluginClaimedTwice("no-telemetry".into()))
    );
    assert_eq!(
        build_index(vec![module(
            "a",
            &[("One", Some("clear-urls")), ("Two", Some("clear-urls"))]
        )]),
        Err(ManifestError::PluginClaimedTwice("clear-urls".into()))
    );
}

#[test]
fn index_round_trips_json() {
    let index = sample();
    let bytes = index.to_json();
    assert_eq!(Index::from_json(&bytes), Ok(index.clone()));
    assert_eq!(bytes, index.to_json());
}

#[test]
fn index_rejects_schema_2() {
    let json = String::from_utf8(sample().to_json()).unwrap();
    let bumped = json.replacen("\"schema\":1", "\"schema\":2", 1);
    assert_ne!(json, bumped);
    assert_eq!(
        Index::from_json(bumped.as_bytes()),
        Err(ManifestError::SchemaUnsupported(2))
    );
    assert!(matches!(
        Index::from_json(b"{\"schema\":1"),
        Err(ManifestError::Parse(_))
    ));
}

#[test]
fn finds_the_toggle_for_a_plugin() {
    let index = sample();
    let (module, toggle) = index.toggle_for_plugin("no-telemetry").unwrap();
    assert_eq!(module.id.as_str(), "privacy-shield");
    assert_eq!(toggle.id.as_str(), "NoTrack");
    assert!(index.toggle_for_plugin("clear-urls").is_none());
    assert!(index.toggle_for_plugin("NoRPC").is_none());
}

fn aliased(id: &str, toggle: &str, vencord: &str) -> Module {
    parse(&format!(
        "id = \"{id}\"\nname = \"{id}\"\nsummary = \"About {id}\"\ntier = \"P1\"\n\
         version = \"1.0.0\"\nauthors = []\n\n[[toggle]]\nid = \"{toggle}\"\ntitle = \"T\"\n\
         description = \"A toggle used in tests.\"\nshows = \"Nowhere, it only exists in tests.\"\n\
         risk = [\"cosmetic\"]\ndefault = false\nstatus = \"shipped\"\nvencord = [{vencord}]\n"
    ))
    .unwrap()
}

#[test]
fn vencord_name_claimed_twice_is_refused() {
    assert_eq!(
        build_index(vec![
            aliased("a", "Translate", "\"Translate\", \"Translate+\""),
            aliased("b", "TranslatePlus", "\"Translate+\""),
        ]),
        Err(ManifestError::VencordNameClaimedTwice("Translate+".into()))
    );
    assert_eq!(
        build_index(vec![
            module("a", &[("ClearUrls", None)]),
            aliased("b", "Links", "\"ClearUrls\""),
        ]),
        Err(ManifestError::VencordNameClaimedTwice("ClearUrls".into()))
    );
}

#[test]
fn toggle_for_vencord_finds_aliases() {
    let index = build_index(vec![
        aliased(
            "message-logger",
            "MessageLogger",
            "\"MessageLogger\", \"MessageLoggerEnhanced\"",
        ),
        module("declutter", &[("NoF1", None)]),
    ])
    .unwrap();
    for name in ["MessageLogger", "MessageLoggerEnhanced"] {
        let (module, toggle) = index.toggle_for_vencord(name).unwrap();
        assert_eq!(module.id.as_str(), "message-logger");
        assert_eq!(toggle.id.as_str(), "MessageLogger");
    }
    assert_eq!(
        index.toggle_for_vencord("NoF1").unwrap().1.id.as_str(),
        "NoF1"
    );
    assert!(index.toggle_for_vencord("messagelogger").is_none());
    assert!(index.toggle_for_vencord("Translate").is_none());
    assert_eq!(Index::from_json(&index.to_json()), Ok(index));
}
