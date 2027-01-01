use std::fs;
use std::path::PathBuf;

use plumecord_themes::Color;
use plumecord_themes::accounts::{Followed, Older, elsewhere, follow, set_each};
use plumecord_themes::store::{
    DIR, Dirs, Id, STATE, Worn, add_bytes, current, delete, image_path, keep_image, list, select,
    set_look, set_song, state, worn,
};
use plumecord_themes::theme::{Theme, Wallpaper};
use serde_json::Value;
use tempfile::TempDir;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01 wallpaper bytes";
const MINE: &[u8] = b"plumecord-theme = 1\nname = \"Mine\"\n[palette]\naccent = \"#2f81f7\"\n";
const ANNA: u64 = 11;
const BEN: u64 = 22;

fn setup() -> (TempDir, Dirs) {
    let temp = TempDir::new().unwrap();
    let home = temp.path().join("home");
    let themes = home.join("themes");
    fs::create_dir_all(&themes).unwrap();
    (temp, Dirs { home, themes })
}

const fn none(_: &str) -> Option<String> {
    None
}

fn pictured(dirs: &Dirs) -> (Theme, String) {
    let sha = keep_image(PNG, dirs).unwrap();
    let look = Theme {
        wallpaper: Some(Wallpaper {
            image: Some(sha.clone()),
            ..Wallpaper::default()
        }),
        ..Theme::default()
    };
    (look, sha)
}

fn red() -> Theme {
    let mut look = Theme::default();
    look.colors
        .insert("palette.accent".to_owned(), Color::rgb(0xe0, 0x30, 0x30));
    look
}

fn wallpaper(dirs: &Dirs) -> Option<String> {
    current(dirs)?.wallpaper?.image
}

fn file(dirs: &Dirs, name: &str) -> PathBuf {
    dirs.home.join(DIR).join(name)
}

fn change_state(dirs: &Dirs, change: impl FnOnce(&mut Value)) {
    let path = file(dirs, STATE);
    let mut raw = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut raw);
    fs::write(path, serde_json::to_vec(&raw).unwrap()).unwrap();
}

fn with_anna(dirs: &Dirs) -> (Worn, String) {
    select(Some(&Id::BuiltIn("nightfall")), dirs, &none).unwrap();
    let (look, sha) = pictured(dirs);
    set_look(&look, dirs, &none).unwrap();
    set_song(true, dirs).unwrap();
    assert_eq!(set_each(true, Some(ANNA), dirs), Ok(Older::Nothing));
    (worn(dirs).unwrap(), sha)
}

#[test]
fn each_account_gets_its_theme_and_wallpaper_back() {
    let (_temp, dirs) = setup();
    let (anna, sha) = with_anna(&dirs);
    assert_eq!(follow(BEN, &dirs, &none), Ok(Followed::Same));
    assert_eq!(worn(&dirs).unwrap(), anna, "a new account keeps what is on");
    let slug = add_bytes(MINE, &dirs).unwrap().slug;
    select(Some(&Id::Mine(slug.clone())), &dirs, &none).unwrap();
    set_look(&red(), &dirs, &none).unwrap();
    set_song(false, &dirs).unwrap();
    let ben = worn(&dirs).unwrap();
    assert!(image_path(&sha, &dirs).is_some(), "the other one uses it");

    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Changed));
    assert_eq!(worn(&dirs).unwrap(), anna);
    assert!(state(&dirs).song);
    assert_eq!(elsewhere(&slug, Some(ANNA), &dirs), Some(true));
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Same));

    assert_eq!(follow(BEN, &dirs, &none), Ok(Followed::Changed));
    assert_eq!(worn(&dirs).unwrap(), ben);
    assert!(!state(&dirs).song);
    follow(ANNA, &dirs, &none).unwrap();
    assert_eq!(worn(&dirs).unwrap(), anna);
}

#[test]
fn deleting_a_theme_keeps_what_another_account_made_of_it() {
    let (_temp, dirs) = setup();
    with_anna(&dirs);
    let slug = add_bytes(MINE, &dirs).unwrap().slug;
    select(Some(&Id::Mine(slug.clone())), &dirs, &none).unwrap();
    let (look, sha) = pictured(&dirs);
    set_look(&look, &dirs, &none).unwrap();
    follow(BEN, &dirs, &none).unwrap();
    select(None, &dirs, &none).unwrap();
    delete(&slug, &dirs).unwrap();
    assert!(!file(&dirs, "account-11.toml").exists());
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Changed));
    assert_eq!(wallpaper(&dirs), Some(sha.clone()));

    set_look(&red(), &dirs, &none).unwrap();
    set_each(false, None, &dirs).unwrap();
    let Some(Id::Mine(slug)) = state(&dirs).theme else {
        panic!("a theme of its own");
    };
    select(None, &dirs, &none).unwrap();
    assert_eq!(elsewhere(&slug, Some(BEN), &dirs), Some(true));
    delete(&slug, &dirs).unwrap();
    assert!(image_path(&sha, &dirs).is_some(), "off, but still saved");
}

#[test]
fn what_cannot_become_a_theme_is_never_written_over() {
    let (_temp, dirs) = setup();
    with_anna(&dirs);
    set_each(false, None, &dirs).unwrap();
    select(None, &dirs, &none).unwrap();
    let held = file(&dirs, "account-11.toml");
    let text = fs::read(&held).unwrap();
    fs::remove_file(&held).unwrap();
    fs::create_dir(&held).unwrap();
    assert!(set_each(true, Some(ANNA), &dirs).is_err());
    assert!(!state(&dirs).each, "it can't be opened, so it stays off");
    fs::remove_dir(&held).unwrap();
    fs::write(&held, b"plumecord-theme = [").unwrap();
    assert_eq!(set_each(true, Some(ANNA), &dirs), Ok(Older::Aside));
    let aside = fs::read(file(&dirs, "account-11-older.toml")).unwrap();
    assert_eq!(aside, b"plumecord-theme = [");

    fs::write(&held, &text).unwrap();
    change_state(&dirs, |raw| raw["accounts"] = Value::Null);
    follow(BEN, &dirs, &none).unwrap();
    let aside = fs::read(file(&dirs, "account-11-older-2.toml")).unwrap();
    assert_eq!(aside, text, "its entry was lost, its file was not");
}

#[test]
fn trying_again_makes_no_copies_and_it_can_always_be_turned_off() {
    let (_temp, dirs) = setup();
    with_anna(&dirs);
    let before = list(&dirs).unwrap().len();
    let look = file(&dirs, "look.toml");
    fs::copy(&look, file(&dirs, "account-11.toml")).unwrap();
    follow(BEN, &dirs, &none).unwrap();
    assert_eq!(list(&dirs).unwrap().len(), before);
    assert!(!file(&dirs, "account-11-older.toml").exists());

    let _ = fs::remove_file(&look);
    fs::create_dir(&look).unwrap();
    assert!(follow(ANNA, &dirs, &none).is_err());
    assert_eq!(set_each(false, None, &dirs), Ok(Older::Nothing));
    assert!(!state(&dirs).each);
}

#[test]
fn work_done_after_a_failed_switch_becomes_a_theme() {
    let (_temp, dirs) = setup();
    with_anna(&dirs);
    follow(BEN, &dirs, &none).unwrap();
    change_state(&dirs, |raw| raw["coming_account"] = "11".into());
    let before = list(&dirs).unwrap().len();
    set_look(&red(), &dirs, &none).unwrap();
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Changed));
    let listed = list(&dirs).unwrap();
    assert_eq!(listed.len(), before + 1);
    assert!(
        listed
            .iter()
            .any(|listed| listed.theme.colors.get("palette.accent")
                == red().colors.get("palette.accent")
                && matches!(listed.id, Id::Mine(_)))
    );
}

#[test]
fn colors_of_the_song_leave_an_unreadable_theme_alone() {
    let (_temp, dirs) = setup();
    let (anna, _) = with_anna(&dirs);
    follow(BEN, &dirs, &none).unwrap();
    let held = file(&dirs, "account-11.toml");
    let text = fs::read(&held).unwrap();
    fs::write(&held, b"plumecord-theme = [").unwrap();
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Unread));
    set_song(true, &dirs).unwrap();
    follow(BEN, &dirs, &none).unwrap();
    fs::write(&held, text).unwrap();
    follow(ANNA, &dirs, &none).unwrap();
    assert_eq!(worn(&dirs).unwrap(), anna);
}

#[test]
fn a_switch_cut_off_halfway_never_saves_the_half() {
    let (_temp, dirs) = setup();
    let (anna, _) = with_anna(&dirs);
    follow(BEN, &dirs, &none).unwrap();
    set_look(&red(), &dirs, &none).unwrap();
    let ben = worn(&dirs).unwrap();
    follow(ANNA, &dirs, &none).unwrap();
    change_state(&dirs, |raw| raw["coming_account"] = "22".into());
    fs::remove_file(file(&dirs, "look.toml")).unwrap();
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Changed));
    assert_eq!(worn(&dirs).unwrap(), anna);
    assert_eq!(follow(BEN, &dirs, &none), Ok(Followed::Changed));
    assert_eq!(worn(&dirs).unwrap(), ben);
}

#[test]
fn a_theme_that_cannot_be_read_stays_saved() {
    let (_temp, dirs) = setup();
    let (anna, _) = with_anna(&dirs);
    follow(BEN, &dirs, &none).unwrap();
    select(None, &dirs, &none).unwrap();
    let held = file(&dirs, "account-11.toml");
    let text = fs::read(&held).unwrap();
    fs::write(&held, b"plumecord-theme = [").unwrap();
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Unread));
    assert_eq!(worn(&dirs).unwrap(), Worn::default());
    follow(BEN, &dirs, &none).unwrap();
    fs::write(&held, text).unwrap();
    assert_eq!(follow(ANNA, &dirs, &none), Ok(Followed::Changed));
    assert_eq!(worn(&dirs).unwrap(), anna);
}

#[test]
fn turning_it_off_and_on_loses_nothing() {
    let (_temp, dirs) = setup();
    let (anna, sha) = with_anna(&dirs);
    set_each(false, None, &dirs).unwrap();
    assert_eq!(worn(&dirs).unwrap(), anna);
    assert_eq!(follow(BEN, &dirs, &none), Ok(Followed::Same));
    select(Some(&Id::BuiltIn("carbon")), &dirs, &none).unwrap();
    set_look(&red(), &dirs, &none).unwrap();
    let before = list(&dirs).unwrap().len();
    let now = worn(&dirs).unwrap();
    assert_eq!(set_each(true, Some(ANNA), &dirs), Ok(Older::Theme));
    assert_eq!(worn(&dirs).unwrap(), now, "what is on stays on");
    let listed = list(&dirs).unwrap();
    assert_eq!(listed.len(), before + 1);
    assert!(listed.iter().any(|listed| {
        let wallpaper = listed.theme.wallpaper.as_ref();
        wallpaper.and_then(|wallpaper| wallpaper.image.as_ref()) == Some(&sha)
    }));
    follow(BEN, &dirs, &none).unwrap();
    follow(ANNA, &dirs, &none).unwrap();
    assert!(image_path(&sha, &dirs).is_some());
}
