use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use plumecord_manifest::{Backend, Index, Risk, Source, Status, build_index, parse};
use plumecord_settings_ui::model::{PluginView, Snapshot, ToggleState, calls, cards, page};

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
    assert!(toggle.shows.contains("load once each"));
    assert_eq!(
        toggle.upstream.as_ref().map(|upstream| upstream.source),
        Some(Source::BetterDiscord)
    );
    assert_eq!(
        toggle.import["EmojiReplace"]["set"].to.as_deref(),
        Some("set")
    );
}

#[test]
fn native_rows_follow_switch_rows() {
    let index = repo_index();
    let snapshot = Snapshot {
        index: &index,
        plugins: &[],
    };
    let mut native = 0;
    for module in &index.modules {
        let rows = page(&snapshot, module.id.as_str(), "").unwrap();
        let switches = rows.iter().take_while(|row| !row.built_in).count();
        assert!(
            rows[switches..].iter().all(|row| row.built_in),
            "{}",
            module.id
        );
        for row in &rows[switches..] {
            let toggle = module
                .toggles
                .iter()
                .find(|toggle| toggle.id.as_str() == row.id)
                .unwrap();
            assert_eq!(toggle.status, Status::Native, "{}", row.id);
            assert_eq!(row.description, toggle.shows);
            assert_eq!(row.state, ToggleState::Off);
            assert!(row.risks.is_empty() && row.info().is_empty(), "{}", row.id);
            assert!(!row.enabled && row.settings.is_empty() && row.confirm.is_none());
            assert!(calls(&snapshot, &row.target, true).is_empty(), "{}", row.id);
            assert!(
                calls(&snapshot, &row.target, false).is_empty(),
                "{}",
                row.id
            );
            native += 1;
        }
    }
    assert!(native >= 4);

    let media = page(&snapshot, "media-viewer", "").unwrap();
    let ids: Vec<&str> = media
        .iter()
        .filter(|row| row.built_in)
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(ids, ["ImageZoom", "MediaPlaybackSpeed"]);
    let found = cards(&snapshot, "ImageZoom");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "media-viewer");
    assert_eq!(found[0].total, 11);
}

#[test]
fn everyday_words_find_shipped_features() {
    let index = repo_index();
    let snapshot = Snapshot {
        index: &index,
        plugins: &[],
    };
    for (query, wanted) in [
        ("youtube ads", "BetterYouTubeEmbeds"),
        ("favorites", "FavoriteAnything"),
        ("nickname", "ShowMeYourName"),
        ("tiktok", "FixEmbeds"),
        ("who is typing", "TypingTweaks"),
    ] {
        let found = index
            .modules
            .iter()
            .flat_map(|module| page(&snapshot, module.id.as_str(), query).unwrap())
            .any(|row| row.id == wanted);
        assert!(found, "{query}");
    }
}

#[test]
fn only_toggles_with_an_outside_service_are_tagged() {
    let index = repo_index();
    let snapshot = Snapshot {
        index: &index,
        plugins: &[],
    };
    let tagged: Vec<String> = index
        .modules
        .iter()
        .flat_map(|module| page(&snapshot, module.id.as_str(), "").unwrap())
        .filter(|row| row.third_party)
        .map(|row| row.id)
        .collect();
    assert_eq!(
        tagged,
        [
            "Translate",
            "FixEmbeds",
            "Dearrow",
            "BetterYouTubeEmbeds",
            "ReplaceGoogleSearch",
            "EmojiReplace",
            "ReverseImageSearch",
            "ReviewDB",
            "GlobalBadges",
        ]
    );
    let rows = page(&snapshot, "expressions", "").unwrap();
    let names = rows.iter().find(|row| row.id == "GifNames").unwrap();
    assert!(names.risks.contains(&Risk::ThirdParty));
    assert!(!names.info().contains("Third-party"));
    let sends = |module: &str, id: &str| {
        let rows = page(&snapshot, module, "").unwrap();
        let row = rows.iter().find(|row| row.id == id).unwrap();
        row.info().contains("Sends requests")
    };
    assert!(!sends("media-viewer", "BetterGifAltText"));
    assert!(!sends("composer-commands", "SilentTyping"));
    assert!(sends("notifications-pings", "SessionNotifier"));
    assert!(sends("expressions", "WhoReacted"));
}

#[test]
fn an_idea_of_ones_own_is_credited_to_plumecord() {
    let mut index = repo_index();
    let credit = |index: &Index| {
        let snapshot = Snapshot {
            index,
            plugins: &[],
        };
        page(&snapshot, "notifications-pings", "")
            .unwrap()
            .into_iter()
            .find(|row| row.id == "OpenAccountBadge")
            .and_then(|row| row.credit)
    };
    assert_eq!(credit(&index).as_deref(), Some("Made for Plumecord"));

    let toggle = index
        .modules
        .iter_mut()
        .flat_map(|module| &mut module.toggles)
        .find(|toggle| toggle.id.as_str() == "OpenAccountBadge")
        .unwrap();
    toggle.upstream.as_mut().unwrap().authors = vec!["ada".to_owned(), "bob".to_owned()];
    assert_eq!(
        credit(&index).as_deref(),
        Some("Made for Plumecord by ada, bob")
    );
}
