use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use plumecord_themes::library::{
    AddError, Added, Dirs, Entry, From, LIBRARY, Library, add, held, put_back, refresh, remove,
    vencord_themes,
};
use tempfile::TempDir;

struct Setup {
    _root: TempDir,
    dirs: Dirs,
    vencord: PathBuf,
}

fn setup() -> Setup {
    let root = TempDir::new().unwrap();
    let home = root.path().join("plumecord");
    let themes = root.path().join("themes");
    let vencord = root.path().join("Vencord").join("themes");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&vencord).unwrap();
    Setup {
        dirs: Dirs {
            home,
            themes,
            vencord: vec![("Vencord".to_owned(), vencord.clone())],
        },
        vencord,
        _root: root,
    }
}

const fn none(_: &str) -> Option<String> {
    None
}

fn never(url: &str) -> Result<Vec<u8>, String> {
    panic!("fetched {url}")
}

#[test]
fn github_page_link_is_explained() {
    let setup = setup();
    let error = add(
        &link("https://github.com/refact0r/midnight-discord/blob/master/midnight.theme.css"),
        &setup.dirs,
        &mut never,
        &none,
        1,
    )
    .unwrap_err();
    assert_eq!(error, AddError::GitHubPage);
    assert_eq!(
        error.to_string(),
        "This is a GitHub page. Open the file there, press Raw and use that link"
    );
    let raw = add_link(
        &setup,
        "https://raw.githubusercontent.com/refact0r/midnight-discord/master/midnight.theme.css",
        THEME,
    );
    assert!(raw.is_ok(), "{raw:?}");
}

#[test]
fn local_link_is_never_fetched() {
    let setup = setup();
    for (url, expected) in [
        ("http://x.github.io/a.css", AddError::NotHttps),
        ("file:///C:/a.css", AddError::NotHttps),
        ("https://localhost/a.css", AddError::Local),
        ("https://127.0.0.1/a.css", AddError::Local),
        ("https://10.0.0.1/a.css", AddError::Local),
        ("https://printer.local/a.css", AddError::Local),
        ("https://user@x.github.io/a.css", AddError::Local),
        ("@dark https://[::1]/a.css", AddError::Local),
        ("https://nas/a.css", AddError::Local),
        ("https://x.github.io/a b.css", AddError::Malformed),
    ] {
        let error = add(&link(url), &setup.dirs, &mut never, &none, 1).unwrap_err();
        assert_eq!(error, expected, "{url}");
    }
    assert!(!setup.dirs.themes.exists());
    assert!(!setup.dirs.home.join(LIBRARY).exists());
}

#[test]
fn errors_never_quote_content() {
    let setup = setup();
    let html: &'static str = Box::leak(format!("<!DOCTYPE html><p>{MARKER}</p>").into_boxed_str());
    let binary: &'static [u8] = Box::leak(
        [&[0xff, 0xfe][..], MARKER.as_bytes()]
            .concat()
            .into_boxed_slice(),
    );
    let large: &'static str =
        Box::leak(format!("/* {MARKER} */{}", " ".repeat(1 << 20)).into_boxed_str());
    let colorless: &'static str =
        Box::leak(format!("/* {MARKER} */ .x {{ color: red; }}").into_boxed_str());
    let mut errors = Vec::new();
    let mut failing = |_: &str| Err(format!("HTTP 500 {MARKER}"));
    errors.push(add(&link(LINK), &setup.dirs, &mut failing, &none, 1).unwrap_err());
    let mut binary_fetch = |_: &str| Ok(binary.to_vec());
    errors.push(add(&link(LINK), &setup.dirs, &mut binary_fetch, &none, 1).unwrap_err());
    for body in [html, large, colorless] {
        errors.push(add_link(&setup, LINK, body).unwrap_err());
    }
    assert_eq!(
        errors,
        [
            AddError::Download {
                host: "refact0r.github.io".to_owned()
            },
            AddError::NotCss,
            AddError::NotCss,
            AddError::TooLarge,
            AddError::NoColors,
        ]
    );
    let all = [
        AddError::NotHttps,
        AddError::Local,
        AddError::GitHubPage,
        AddError::Download {
            host: "refact0r.github.io".to_owned(),
        },
        AddError::TooLarge,
        AddError::NotCss,
        AddError::NoColors,
        AddError::EmojiSet("Apple"),
        AddError::Missing,
        AddError::Gone,
        AddError::Save,
        AddError::Malformed,
        AddError::Library,
        AddError::Incomplete,
    ];
    let texts: Vec<String> = all.iter().map(ToString::to_string).collect();
    assert_eq!(
        texts,
        [
            "Theme links start with https://",
            "Plumecord does not download from this computer or your local network",
            "This is a GitHub page. Open the file there, press Raw and use that link",
            "Could not download the theme from refact0r.github.io",
            "The theme is larger than 1 MB",
            "The link does not lead to a CSS file",
            "Plumecord found no colors in this theme",
            "This is the EmojiReplace emoji set (Apple). Pick it under Look & Feel, Emoji set",
            "The theme is no longer in Vencord's themes folder",
            "Plumecord does not know where this theme came from",
            "Could not save the theme",
            "The link holds spaces or characters a web address cannot have",
            "Plumecord could not read its list of added themes, so it changed nothing",
            "Some of the theme's files could not be downloaded, so Plumecord kept the saved version",
        ]
    );
    for error in &errors {
        assert!(!error.to_string().contains(MARKER));
        assert!(!format!("{error:?}").contains(MARKER));
    }
    assert!(!setup.dirs.themes.exists());
    assert!(!setup.dirs.home.join(LIBRARY).exists());
}
