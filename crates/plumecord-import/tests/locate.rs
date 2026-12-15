use std::fs;
use std::path::Path;

use plumecord_import::{Install, Kind, Roots, find};

fn plant(root: &Path, kind: Kind) {
    let dir = root.join(kind.folder()).join("settings");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("settings.json"), br#"{"plugins":{}}"#).unwrap();
}

#[test]
fn finds_each_kind_under_its_folder() {
    let root = tempfile::tempdir().unwrap();
    for kind in Kind::ALL {
        plant(root.path(), kind);
    }
    let found = find(&Roots(vec![root.path().to_owned()]));
    assert_eq!(found.len(), 4);
    for (install, kind) in found.iter().zip(Kind::ALL) {
        assert_eq!(
            install,
            &Install {
                kind,
                settings: root
                    .path()
                    .join(kind.folder())
                    .join("settings")
                    .join("settings.json"),
                themes: root.path().join(kind.folder()).join("themes"),
            }
        );
    }
    assert_eq!(
        Kind::ALL.map(Kind::folder),
        ["Vencord", "Equicord", "vesktop", "equibop"]
    );
    assert_eq!(
        Kind::ALL.map(Kind::name),
        ["Vencord", "Equicord", "Vesktop", "Equibop"]
    );
    assert_eq!(
        serde_json::to_string(&Kind::Vesktop).unwrap(),
        "\"Vesktop\""
    );
}

#[test]
fn missing_settings_is_not_an_install() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("Vencord").join("settings")).unwrap();
    fs::create_dir_all(
        root.path()
            .join("Equicord")
            .join("settings")
            .join("settings.json"),
    )
    .unwrap();
    plant(root.path(), Kind::Equibop);
    let found = find(&Roots(vec![root.path().to_owned()]));
    assert_eq!(
        found.iter().map(|install| install.kind).collect::<Vec<_>>(),
        [Kind::Equibop]
    );
}
