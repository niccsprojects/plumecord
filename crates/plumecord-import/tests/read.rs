use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use plumecord_import::{
    Install, Kind, ReadError, Roots, Setup, Withheld, find, looks_secret, parse, read,
};
use serde_json::json;

const FIXTURE: &[u8] = include_bytes!("fixtures/secrets.json");
const TOKEN: &str = "SYNTHETICxTOKENxPARTxONE.Gabcde.SYNTHETICxTOKENxPARTxTWO";

fn themes() -> PathBuf {
    PathBuf::from("themes")
}

fn setup() -> Setup {
    parse(Kind::Vencord, &themes(), FIXTURE).unwrap()
}

fn debug(setup: &Setup) -> String {
    format!("{setup:?}")
}

fn withheld(plugin: Option<&str>, key: &str) -> Withheld {
    Withheld {
        plugin: plugin.map(str::to_owned),
        key: key.to_owned(),
    }
}

fn install_in(root: &Path, bytes: &[u8]) -> Install {
    let base = root.join(Kind::Vencord.folder());
    fs::create_dir_all(base.join("settings")).unwrap();
    fs::create_dir_all(base.join("themes")).unwrap();
    let settings = base.join("settings").join("settings.json");
    fs::write(&settings, bytes).unwrap();
    Install {
        kind: Kind::Vencord,
        settings,
        themes: base.join("themes"),
    }
}

#[test]
fn cloud_section_is_never_read() {
    let setup = setup();
    let text = debug(&setup);
    assert!(!text.contains("cloud"), "{text}");
    assert_eq!(setup.other_core, [""; 0]);
}

#[test]
fn token_shaped_values_are_withheld() {
    let setup = setup();
    for key in ["note", "nested", "list"] {
        assert!(
            setup.withheld.contains(&withheld(Some("SomePlugin"), key)),
            "{key}"
        );
    }
    assert_eq!(
        setup.plugins["SomePlugin"].settings,
        BTreeMap::from([("greeting".to_owned(), json!("hello"))])
    );
    let text = debug(&setup);
    assert!(!text.contains("SYNTHETIC"), "{text}");
    let serialized = serde_json::to_string(&setup.plugins).unwrap();
    assert!(!serialized.contains("SYNTHETIC"));
}

#[test]
fn secret_patterns_are_recognised() {
    assert!(looks_secret(&json!(TOKEN)));
    assert!(looks_secret(&json!(format!("my token is {TOKEN} ok"))));
    assert!(looks_secret(&json!(format!("mfa.{}", "a".repeat(40)))));
    assert!(looks_secret(&json!(
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2ln"
    )));
    assert!(looks_secret(&json!([1, [{"x": TOKEN}]])));
    assert!(looks_secret(&json!({"apiKey": "plain"})));
    assert!(looks_secret(&json!({ TOKEN: 1 })));
    assert!(!looks_secret(&json!("mfa.short")));
    assert!(!looks_secret(&json!("eyJ.only-one")));
    assert!(!looks_secret(&json!("short.parts.here")));
    assert!(!looks_secret(&json!("https://example.com/some.file.css")));
    assert!(!looks_secret(
        &json!({"showAuthor": true, "list": ["a", 1]})
    ));
}

#[test]
fn theme_names_cannot_leave_the_themes_folder() {
    let bytes = json!({"plugins": {}, "enabledThemes": ["..", ".", "", ".css", "C:x.css", "a\\b.css", "../x.css", "a/b.css", "CON", "nul.css", "com1.theme.css", "a.css. ", "x.css ", "theme.txt"]})
        .to_string();
    let setup = parse(Kind::Vencord, &themes(), bytes.as_bytes()).unwrap();
    assert_eq!(setup.themes, 0);
}

#[test]
fn truncated_file_is_not_an_empty_setup() {
    let half = &FIXTURE[..FIXTURE.len() / 2];
    assert_eq!(
        parse(Kind::Vencord, &themes(), half),
        Err(ReadError::NotJson)
    );
    let root = tempfile::tempdir().unwrap();
    let install = install_in(root.path(), half);
    assert_eq!(read(&install), Err(ReadError::NotJson));
}

type Listing = Vec<(PathBuf, Option<Vec<u8>>, SystemTime)>;

fn listing(dir: &Path, out: &mut Listing) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let meta = fs::symlink_metadata(&path).unwrap();
        let modified = meta.modified().unwrap();
        if meta.is_dir() {
            out.push((path.clone(), None, modified));
            listing(&path, out);
        } else {
            out.push((path.clone(), Some(fs::read(&path).unwrap()), modified));
        }
    }
}

#[test]
fn reading_leaves_the_vencord_folder_untouched() {
    let root = tempfile::tempdir().unwrap();
    let install = install_in(root.path(), FIXTURE);
    fs::write(install.themes.join("good.theme.css"), b"body{}").unwrap();
    fs::write(install.settings.with_file_name("quickCss.css"), b"a{}").unwrap();
    let mut before = Vec::new();
    listing(root.path(), &mut before);

    let found = find(&Roots(Some(root.path().to_owned())));
    assert_eq!(found, std::slice::from_ref(&install));
    let setup = read(&found[0]).unwrap();
    assert_eq!(
        setup,
        parse(Kind::Vencord, &install.themes, FIXTURE).unwrap()
    );

    let mut after = Vec::new();
    listing(root.path(), &mut after);
    assert_eq!(before, after);
}
