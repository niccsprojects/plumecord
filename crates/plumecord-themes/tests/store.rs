use std::fs;
use std::path::{Path, PathBuf};

use plumecord_themes::Color;
use plumecord_themes::compile::{COMPILER, header};
use plumecord_themes::store::{
    ACTIVE, DIR, Dirs, Id, LOOK, MIGRATED, Migrated, OLD, OldTheme, STATE, StoreError, WALLPAPERS,
    add_bytes, add_link, broken, current, delete, delete_old, duplicate, export, export_file,
    forget_image, image_path, keep_image, look, migrate, old, save, select, set_advanced, set_look,
    stale, state,
};
use plumecord_themes::theme::{FORMAT, Theme, Wallpaper, parse, write_shared};
use tempfile::TempDir;

const MINE: &str = "plumecord-theme = 1\nname = \"Mine\"\n[palette]\naccent = \"#2f81f7\"\n";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01 wallpaper bytes";
const RED: Color = Color::rgb(0xe0, 0x30, 0x30);

struct Setup {
    _temp: TempDir,
    dirs: Dirs,
}

fn setup() -> Setup {
    let temp = TempDir::new().unwrap();
    let home = temp.path().join("home");
    let themes = home.join("themes");
    fs::create_dir_all(&themes).unwrap();
    Setup {
        _temp: temp,
        dirs: Dirs { home, themes },
    }
}

const fn none(_: &str) -> Option<String> {
    None
}

fn never(url: &str) -> Result<Vec<u8>, String> {
    panic!("fetched {url}")
}

fn store(dirs: &Dirs) -> PathBuf {
    dirs.home.join(DIR)
}

fn accent(color: Color) -> Theme {
    let mut look = Theme::default();
    look.colors.insert("palette.accent".to_owned(), color);
    look
}

fn with_wallpaper(name: &str) -> Vec<u8> {
    let theme = Theme {
        name: name.to_owned(),
        wallpaper: Some(Wallpaper {
            dim: 0.25,
            ..Wallpaper::default()
        }),
        ..Theme::default()
    };
    write_shared(&theme, Some(PNG)).into_bytes()
}

fn sha_of(dirs: &Dirs, slug: &str) -> String {
    let bytes = fs::read(store(dirs).join(format!("{slug}.theme.toml"))).unwrap();
    parse(&bytes).unwrap().wallpaper.unwrap().image.unwrap()
}

fn mine(slug: &str) -> Id {
    Id::Mine(slug.to_owned())
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        },
    );
    names.sort();
    names
}

#[test]
fn selecting_a_theme_compiles_the_active_file() {
    let s = setup();
    assert!(!stale(&s.dirs));
    select(Some(&Id::BuiltIn("nightfall")), &s.dirs, &none).unwrap();
    let css = fs::read_to_string(s.dirs.themes.join(ACTIVE)).unwrap();
    assert!(css.contains("@name Nightfall"));
    let (format, compiler, sha) = header(&css).unwrap();
    assert_eq!((format, compiler, sha.len()), (FORMAT, COMPILER, 64));
    assert!(!stale(&s.dirs));
    assert_eq!(state(&s.dirs).theme, Some(Id::BuiltIn("nightfall")));
    let saved = fs::read_to_string(store(&s.dirs).join(STATE)).unwrap();
    assert!(saved.contains("builtin/nightfall"), "{saved}");
    set_advanced(true, &s.dirs).unwrap();
    assert!(state(&s.dirs).advanced);
    assert_eq!(state(&s.dirs).theme, Some(Id::BuiltIn("nightfall")));
    select(None, &s.dirs, &none).unwrap();
    assert_eq!(state(&s.dirs).theme, None);
    assert!(state(&s.dirs).advanced);
    assert_eq!(current(&s.dirs), None);
    assert_eq!(
        select(Some(&mine("nope")), &s.dirs, &none),
        Err(StoreError::Missing)
    );
}

#[test]
fn built_ins_cannot_be_saved_over() {
    let s = setup();
    let theme = Theme::default();
    for slug in ["amoled", "nightfall", "carbon"] {
        assert_eq!(save(&theme, Some(slug), &s.dirs), Err(StoreError::BuiltIn));
        assert_eq!(delete(slug, &s.dirs), Err(StoreError::BuiltIn));
    }
    for slug in ["../amoled", "a/b", "", "UPPER", "x\\y", "-x"] {
        assert_eq!(save(&theme, Some(slug), &s.dirs), Err(StoreError::Missing));
        assert_eq!(delete(slug, &s.dirs), Err(StoreError::Missing));
    }
    assert_eq!(files(&store(&s.dirs)), Vec::<String>::new());
}

#[test]
fn export_with_wallpaper_reads_back_equal() {
    let s = setup();
    let added = add_bytes(&with_wallpaper("Paper"), &s.dirs).unwrap();
    let exported = export(&mine(&added.slug), &s.dirs, true).unwrap();
    assert!(
        exported
            .trim_end()
            .lines()
            .last()
            .unwrap()
            .starts_with("data = ")
    );
    let mut back = parse(exported.as_bytes()).unwrap();
    let wallpaper = back.wallpaper.as_mut().unwrap();
    assert_eq!(wallpaper.data.take().as_deref(), Some(PNG));
    let held = parse(&fs::read(store(&s.dirs).join("paper.theme.toml")).unwrap()).unwrap();
    assert_eq!(back, held);
    let again = add_bytes(exported.as_bytes(), &s.dirs).unwrap();
    assert_eq!(sha_of(&s.dirs, &again.slug), sha_of(&s.dirs, &added.slug));
    assert_eq!(files(&store(&s.dirs).join(WALLPAPERS)).len(), 1);
}

#[test]
fn local_link_is_never_fetched() {
    let s = setup();
    for (url, error) in [
        ("http://a.dev/x.theme.toml", StoreError::NotHttps),
        ("file:///C:/x.theme.toml", StoreError::NotHttps),
        ("x.theme.toml", StoreError::NotHttps),
        ("https://localhost/x.theme.toml", StoreError::Local),
        ("https://127.0.0.1/x.theme.toml", StoreError::Local),
        ("https://192.168.0.2/x.theme.toml", StoreError::Local),
        ("https://[::1]/x.theme.toml", StoreError::Local),
        ("https://nas.local/x.theme.toml", StoreError::Local),
        ("https://user@a.dev/x.theme.toml", StoreError::Local),
        ("https://a.dev/x y.theme.toml", StoreError::Malformed),
        ("https://a..b/x.theme.toml", StoreError::Malformed),
        ("https://thèmes.example/x.theme.toml", StoreError::Malformed),
        ("https://thèmes.local/x.theme.toml", StoreError::Local),
        ("https://a.dev/x\r\n.theme.toml", StoreError::Malformed),
    ] {
        assert_eq!(add_link(url, &s.dirs, &mut never), Err(error), "{url}");
    }
}

#[test]
fn wallpaper_kept_while_a_theme_or_the_look_names_it() {
    let s = setup();
    let first = add_bytes(&with_wallpaper("First"), &s.dirs).unwrap();
    let sha = sha_of(&s.dirs, &first.slug);
    let second = duplicate(&mine(&first.slug), &s.dirs).unwrap();
    assert_eq!(sha_of(&s.dirs, &second), sha);
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    let paper = Theme {
        wallpaper: Some(Wallpaper {
            image: Some(sha.clone()),
            ..Wallpaper::default()
        }),
        ..Theme::default()
    };
    set_look(&paper, &s.dirs, &none).unwrap();
    delete(&first.slug, &s.dirs).unwrap();
    assert!(image_path(&sha, &s.dirs).is_some());
    delete(&second, &s.dirs).unwrap();
    assert!(image_path(&sha, &s.dirs).is_some());
    select(Some(&Id::BuiltIn("carbon")), &s.dirs, &none).unwrap();
    assert_eq!(image_path(&sha, &s.dirs), None);
    let third = add_bytes(&with_wallpaper("Third"), &s.dirs).unwrap();
    assert_eq!(sha_of(&s.dirs, &third.slug), sha);
    save(&Theme::default(), Some(&third.slug), &s.dirs).unwrap();
    assert_eq!(image_path(&sha, &s.dirs), None);
}

#[test]
fn a_damaged_state_is_put_aside_and_themes_can_be_picked_again() {
    let s = setup();
    fs::create_dir_all(store(&s.dirs)).unwrap();
    let path = store(&s.dirs).join(STATE);
    fs::write(&path, "{\"theme\": \"mine/kept\", \"adv").unwrap();
    assert_eq!(state(&s.dirs), plumecord_themes::store::State::default());
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    assert_eq!(state(&s.dirs).theme, Some(Id::BuiltIn("amoled")));
    assert_eq!(
        fs::read_to_string(path.with_file_name("state-broken.json")).unwrap(),
        "{\"theme\": \"mine/kept\", \"adv"
    );
    fs::write(&path, vec![0; 70_000]).unwrap();
    set_advanced(true, &s.dirs).unwrap();
    assert!(state(&s.dirs).advanced);
    assert!(path.with_file_name("state-broken-2.json").exists());
}

#[test]
fn unreadable_state_blocks_writes() {
    let s = setup();
    fs::create_dir_all(store(&s.dirs).join(STATE)).unwrap();
    assert_eq!(set_advanced(true, &s.dirs), Err(StoreError::Save));
    assert_eq!(
        select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none),
        Err(StoreError::Save)
    );
    assert!(store(&s.dirs).join(STATE).is_dir());
    assert!(!s.dirs.themes.join(ACTIVE).exists());
}

fn legacy(s: &Setup) {
    fs::write(
        s.dirs.themes.join("midnight.theme.css"),
        "/**\n * @name Midnight\n */\n",
    )
    .unwrap();
    fs::write(
        s.dirs.themes.join("hand.theme.css"),
        "/**\n * @name Hand\u{202e}made\n */\n",
    )
    .unwrap();
    fs::write(s.dirs.themes.join("plumecord-active.theme.css"), "ours").unwrap();
    fs::write(s.dirs.themes.join("Plumecord-probe.theme.css"), "ours too").unwrap();
    fs::write(s.dirs.themes.join("notes.txt"), "notes").unwrap();
    fs::write(s.dirs.themes.join("data.theme.json"), "{}").unwrap();
    fs::write(
        s.dirs.home.join("theme-sources.json"),
        r#"{"themes":{"midnight.theme.css":{}}}"#,
    )
    .unwrap();
}

#[test]
fn legacy_themes_move_once_and_nothing_is_deleted() {
    let s = setup();
    legacy(&s);
    let before: Vec<(String, Vec<u8>)> = ["midnight.theme.css", "hand.theme.css"]
        .iter()
        .map(|file| {
            (
                (*file).to_owned(),
                fs::read(s.dirs.themes.join(file)).unwrap(),
            )
        })
        .collect();
    let sources = fs::read(s.dirs.home.join("theme-sources.json")).unwrap();
    assert_eq!(
        migrate(&s.dirs, None),
        Migrated {
            moved: 3,
            active_was_old: false
        }
    );
    let old_dir = s.dirs.home.join(OLD);
    for (file, bytes) in &before {
        assert_eq!(&fs::read(old_dir.join(file)).unwrap(), bytes, "{file}");
        assert!(!s.dirs.themes.join(file).exists());
    }
    assert_eq!(
        fs::read(old_dir.join("theme-sources.json")).unwrap(),
        sources
    );
    assert_eq!(
        files(&s.dirs.themes),
        [
            "Plumecord-probe.theme.css",
            "data.theme.json",
            "notes.txt",
            "plumecord-active.theme.css"
        ]
    );
    assert!(store(&s.dirs).join(MIGRATED).exists());
    fs::write(s.dirs.themes.join("later.theme.css"), "later").unwrap();
    assert_eq!(
        migrate(&s.dirs, Some("later.theme.css")),
        Migrated::default()
    );
    assert!(s.dirs.themes.join("later.theme.css").exists());
    assert_eq!(
        old(&s.dirs),
        [
            OldTheme {
                file: "hand.theme.css".to_owned(),
                name: "Handmade".to_owned(),
                from_vencord: false
            },
            OldTheme {
                file: "midnight.theme.css".to_owned(),
                name: "Midnight".to_owned(),
                from_vencord: true
            },
        ]
    );
    assert_eq!(
        delete_old("../themes/notes.txt", &s.dirs),
        Err(StoreError::Missing)
    );
    assert_eq!(
        delete_old("theme-sources.json", &s.dirs),
        Err(StoreError::Missing)
    );
    delete_old("hand.theme.css", &s.dirs).unwrap();
    assert_eq!(
        delete_old("hand.theme.css", &s.dirs),
        Err(StoreError::Missing)
    );
    assert_eq!(old(&s.dirs).len(), 1);
}

#[test]
fn migration_resumes_after_a_partial_move() {
    let s = setup();
    legacy(&s);
    let old_dir = s.dirs.home.join(OLD);
    fs::create_dir_all(&old_dir).unwrap();
    fs::rename(
        s.dirs.themes.join("midnight.theme.css"),
        old_dir.join("midnight.theme.css"),
    )
    .unwrap();
    let moved = migrate(&s.dirs, Some("midnight.theme.css"));
    assert_eq!(
        moved,
        Migrated {
            moved: 2,
            active_was_old: true
        }
    );
    assert_eq!(
        files(&old_dir),
        ["hand.theme.css", "midnight.theme.css", "theme-sources.json"]
    );
    assert!(store(&s.dirs).join(MIGRATED).exists());
}

fn junction(link: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn linked_old_folder_stops_the_migration() {
    let s = setup();
    legacy(&s);
    let elsewhere = s.dirs.home.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    junction(&s.dirs.home.join(OLD), &elsewhere);
    assert_eq!(
        migrate(&s.dirs, Some("hand.theme.css")),
        Migrated::default()
    );
    assert!(s.dirs.themes.join("hand.theme.css").exists());
    assert_eq!(files(&elsewhere), Vec::<String>::new());
    assert!(!store(&s.dirs).join(MIGRATED).exists());
}

#[test]
fn a_damaged_look_is_never_written_over() {
    let s = setup();
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    let sha = keep_image(PNG, &s.dirs).unwrap();
    let damaged = format!("plumecord-theme = 1\n[wallpaper]\nimage = \"{sha}\"\nfit = \"cov");
    fs::write(store(&s.dirs).join(LOOK), &damaged).unwrap();
    assert!(look(&s.dirs).is_err());
    assert!(current(&s.dirs).is_some());
    let listed = broken(&s.dirs);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file, LOOK);
    set_look(&accent(RED), &s.dirs, &none).unwrap();
    assert_eq!(look(&s.dirs).unwrap(), {
        let mut held = accent(RED);
        held.name = look(&s.dirs).unwrap().name;
        held.kept = look(&s.dirs).unwrap().kept;
        held
    });
    let kept = store(&s.dirs).join("look-broken.toml");
    assert_eq!(fs::read_to_string(&kept).unwrap(), damaged);
    assert!(image_path(&sha, &s.dirs).is_some());
    fs::write(store(&s.dirs).join(LOOK), "x = [").unwrap();
    select(Some(&Id::BuiltIn("carbon")), &s.dirs, &none).unwrap();
    assert_eq!(
        fs::read_to_string(store(&s.dirs).join("look-broken-2.toml")).unwrap(),
        "x = ["
    );
    assert_eq!(fs::read_to_string(&kept).unwrap(), damaged);
    forget_image(&sha, &s.dirs);
    assert!(image_path(&sha, &s.dirs).is_some());
    assert_eq!(broken(&s.dirs), []);
}

#[test]
fn a_look_that_cannot_be_read_blocks_the_save() {
    let s = setup();
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    let at = store(&s.dirs).join(LOOK);
    fs::create_dir_all(&at).unwrap();
    assert!(look(&s.dirs).is_err());
    assert!(set_look(&accent(RED), &s.dirs, &none).is_err());
    assert!(select(Some(&Id::BuiltIn("carbon")), &s.dirs, &none).is_err());
    assert_eq!(state(&s.dirs).theme, Some(Id::BuiltIn("amoled")));
    assert!(at.is_dir());
}

#[test]
fn exporting_again_keeps_the_earlier_file() {
    let s = setup();
    add_bytes(MINE.as_bytes(), &s.dirs).unwrap();
    let first = export_file(&mine("mine"), &s.dirs, false).unwrap();
    assert_eq!(export_file(&mine("mine"), &s.dirs, false).unwrap(), first);
    let before = fs::read(&first).unwrap();
    save(&accent(RED), Some("mine"), &s.dirs).unwrap();
    let second = export_file(&mine("mine"), &s.dirs, false).unwrap();
    assert_eq!(second.file_name().unwrap(), "mine-2.theme.toml");
    assert_eq!(fs::read(&first).unwrap(), before);
    assert_ne!(fs::read(&second).unwrap(), before);
}
