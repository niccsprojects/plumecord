use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use plumecord_import::{
    Before, Config, LISTS, Noted, Place, Saved, add, list, note, place, recover, set_place,
    snapshot, write_atomic,
};
use plumecord_themes::store::{self, Dirs, Worn, wear, worn};
use serde_json::{Value, json};

const OLD: &[u8] = br#"{"enabled":["chat"],"settings":{"chat":{"size":3}}}"#;

fn storage(home: &Path) -> Value {
    let file = home
        .join("storage")
        .join(format!("{}.json", LISTS[0].plugin));
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

fn store_lists(home: &Path, value: &Value) {
    let folder = home.join("storage");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}.json", LISTS[0].plugin));
    write_atomic(&file, value.to_string().as_bytes()).unwrap();
}

#[test]
fn a_switch_that_is_cut_off_leaves_the_old_setup_whole() {
    for steps in 0..=3 {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let dirs = Dirs {
            home: home.to_owned(),
            themes: home.join("themes"),
        };
        let themes = plumecord_themes::builtin::BUILT_IN;
        let theme = |at: usize| Worn {
            theme: Some(format!("builtin/{}", themes[at].slug)),
            look: None,
        };
        wear(&theme(0), &dirs, &|_| None).unwrap();
        let look = plumecord_themes::theme::Theme {
            name: "mine to keep".to_owned(),
            ..Default::default()
        };
        store::set_look(&look, &dirs, &|_| None).unwrap();
        let before = worn(&dirs).unwrap();
        assert!(before.look.is_some());
        write_atomic(&home.join("plugins.json"), OLD).unwrap();
        let mut lists = json!({ "other": 7 });
        lists[LISTS[0].key] = json!([{ "name": "hi", "message": "Hello" }]);
        store_lists(home, &lists);
        let old = add(home, &Config::default(), UNIX_EPOCH).unwrap();
        let new = add(home, &Config::default(), UNIX_EPOCH).unwrap();
        assert_eq!(list(home).len(), 2);

        let backup = snapshot(home, UNIX_EPOCH + Duration::from_secs(1)).unwrap();
        let noted = Noted {
            before: Before::Config,
            lists: BTreeMap::from([(LISTS[0].id(), Some(lists[LISTS[0].key].clone()))]),
            theme: None,
            worn: Some(before.clone()),
            in_use: Some(old.clone()),
        };
        note(&backup, &noted).unwrap();
        let moving = Place {
            in_use: Some(old.clone()),
            moving: Some(backup.file_name().unwrap().to_str().unwrap().to_owned()),
        };
        set_place(home, &moving).unwrap();
        if steps > 0 {
            store_lists(home, &json!({ "other": 7 }));
        }
        if steps > 1 {
            wear(&theme(1), &dirs, &|_| None).unwrap();
        }
        if steps > 2 {
            write_atomic(&home.join("plugins.json"), b"{}").unwrap();
        }

        let back = |worn: &Worn| wear(worn, &dirs, &|_| None).unwrap();
        assert!(recover(home, back).unwrap());
        assert_eq!(fs::read(home.join("plugins.json")).unwrap(), OLD);
        assert_eq!(storage(home), lists);
        assert_eq!(worn(&dirs).unwrap(), before);
        assert_eq!(place(home).unwrap().in_use, Some(old));

        let arrived = Place {
            in_use: Some(new),
            moving: None,
        };
        set_place(home, &arrived).unwrap();
        write_atomic(&home.join("plugins.json"), b"{}").unwrap();
        assert!(!recover(home, |_| panic!("a whole switch stays")).unwrap());
        assert_eq!(fs::read(home.join("plugins.json")).unwrap(), b"{}");
    }
}

#[test]
fn an_export_holds_nothing_private() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let file = json!({
        "plumecord_settings": 1,
        "name": "Mika\u{202e}",
        "settings": { "words": {
            "folder": "C:\\Users\\Anna\\Music",
            "linux": "/home/anna/music",
            "slashes": "C:/Users/Anna/Music",
            "share": "\\\\anna-pc\\music",
            "shares": "[{\"to\":\"\\\\\\\\anna-pc\\\\music\"}]",
            "pattern": "[{\"find\":\"\\\\bword\\\\b\"},{\"find\":\"\\\\d+\\\\w\"}]",
            "rules": "[{\"to\":\"D:\\\\Anna\\\\list.txt\"}]",
            "people": "123456789012345678, 223456789012345678",
            "size": 3
        } },
        "lists": { LISTS[1].id(): [{ "text": "anna", "only": ["123456789012345678"] }] },
        "worn": { "theme": "mine/anna", "look": "anna" }
    });
    let saved = Saved::parse(file.to_string().as_bytes()).unwrap().open();
    let config = Config {
        saved,
        worn: Some(Worn {
            theme: Some("mine/anna".to_owned()),
            look: Some("anna".to_owned()),
        }),
    };
    add(home, &config, UNIX_EPOCH).unwrap();
    let held = list(home).remove(0);
    assert_eq!(held.name, "Mika");
    let held = held.config.unwrap();
    assert!(held.worn.is_some());
    let text = String::from_utf8(held.saved.json()).unwrap();
    assert!(text.contains("size") && text.contains("pattern"));
    for private in ["Anna", "anna", "worn", "12345678901234567"] {
        assert!(!text.contains(private), "{private}");
    }
}

fn picture(color: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut writer = png::Encoder::new(&mut bytes, 1, 1).write_header().unwrap();
    writer.write_image_data(&[color]).unwrap();
    drop(writer);
    bytes
}

#[test]
fn going_back_and_forth_keeps_both_wallpapers() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let dirs = Dirs {
        home: home.to_owned(),
        themes: home.join("themes"),
    };
    let choose = |color: u8| {
        let sha = store::keep_image(&picture(color), &dirs).unwrap();
        let look = plumecord_themes::theme::Theme {
            wallpaper: Some(plumecord_themes::theme::Wallpaper {
                image: Some(sha.clone()),
                ..Default::default()
            }),
            ..Default::default()
        };
        store::set_look(&look, &dirs, &|_| None).unwrap();
        sha
    };
    let back_up = |second: u64| {
        let backup = snapshot(home, UNIX_EPOCH + Duration::from_secs(second)).unwrap();
        let noted = Noted {
            worn: Some(worn(&dirs).unwrap()),
            ..Noted::default()
        };
        note(&backup, &noted).unwrap();
        noted.worn.unwrap()
    };
    let first = choose(0);
    let before = back_up(1);
    let second = choose(255);
    let after = back_up(2);
    for worn in [&before, &after, &before] {
        wear(worn, &dirs, &|_| None).unwrap();
        for sha in [&first, &second] {
            assert!(store::image_path(sha, &dirs).is_some());
        }
    }
}
