use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use plumecord_manifest::{Backend, Index, Risk, Source, Status, build_index, parse};
use plumecord_settings_ui::model::{PluginView, Snapshot, ToggleState, page, plugin_about};

fn repo_index() -> Index {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let mut paths: Vec<_> = fs::read_dir(&dir)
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

#[test]
fn emoji_set_names_its_image_host() {
    let index = repo_index();
    let (module, toggle) = index.toggle_for_plugin("emoji-replace").unwrap();
    assert_eq!(module.id.as_str(), "look-feel");
    assert_eq!(toggle.id.as_str(), "EmojiReplace");
    assert_eq!(toggle.status, Status::Shipped);
    assert!(!toggle.default);
    assert!(toggle.risk.iter().eq([&Risk::ThirdParty]));
    assert!(
        toggle
            .shows
            .contains("mwittrien.github.io, a third-party site")
    );
    assert!(toggle.shows.contains("the first time each emoji shows"));
    assert_eq!(
        toggle.upstream.as_ref().map(|upstream| upstream.source),
        Some(Source::BetterDiscord)
    );
    assert_eq!(
        toggle.import["EmojiReplace"]["set"].to.as_deref(),
        Some("set")
    );
}
