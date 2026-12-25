use std::fs;
use std::path::{Path, PathBuf};

use plumecord_themes::Color;
use plumecord_themes::compile::{COMPILER, header};
use plumecord_themes::link::{Refused, allowed};
use plumecord_themes::store::{
    ACTIVE, Added, Brought, Carried, DIR, Dirs, Id, LOOK, MAX_IMAGE, MIGRATED, Migrated, OLD,
    OldTheme, SHARED, STATE, StoreError, WALLPAPERS, add_bytes, add_file, add_link, bake, bring,
    broken, carried, compile_active, current, delete, delete_old, duplicate, export, export_file,
    forget_image, image_path, keep_image, list, look, migrate, missing, old, save, select,
    set_advanced, set_look, stale, state, untouched,
};
use plumecord_themes::theme::{
    FORMAT, FormatError, MAX_FILE, MAX_TEXT, Theme, Wallpaper, parse, write_shared,
};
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
fn look_resets_on_a_theme_switch() {
    let s = setup();
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    set_look(&accent(RED), &s.dirs, &none).unwrap();
    assert_eq!(
        current(&s.dirs).unwrap().colors.get("palette.accent"),
        Some(&RED)
    );
    assert!(
        fs::read_to_string(s.dirs.themes.join(ACTIVE))
            .unwrap()
            .contains("#e03030")
    );
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    assert_eq!(
        look(&s.dirs).unwrap().colors.get("palette.accent"),
        Some(&RED)
    );
    select(Some(&Id::BuiltIn("carbon")), &s.dirs, &none).unwrap();
    assert!(look(&s.dirs).unwrap().colors.is_empty());
    assert!(!store(&s.dirs).join(LOOK).exists());
    assert_eq!(
        current(&s.dirs).unwrap().colors.get("palette.accent"),
        Some(&Color::rgb(0x2f, 0x6f, 0xd6))
    );
    assert!(
        !fs::read_to_string(s.dirs.themes.join(ACTIVE))
            .unwrap()
            .contains("#e03030")
    );
}

#[test]
fn bake_saves_the_merge_and_clears_the_look() {
    let s = setup();
    assert_eq!(bake(&s.dirs, &none), Err(StoreError::Missing));
    select(Some(&Id::BuiltIn("carbon")), &s.dirs, &none).unwrap();
    set_look(&accent(RED), &s.dirs, &none).unwrap();
    let slug = bake(&s.dirs, &none).unwrap();
    assert_eq!(slug, "carbon-mine");
    assert_eq!(state(&s.dirs).theme, Some(mine(&slug)));
    assert!(look(&s.dirs).unwrap().colors.is_empty());
    let baked = current(&s.dirs).unwrap();
    assert_eq!(baked.name, "Carbon (mine)");
    assert_eq!(baked.colors.get("palette.accent"), Some(&RED));
    assert_eq!(
        baked.colors.get("chat.background"),
        Some(&Color::rgb(0x11, 0x14, 0x1a))
    );
    assert!(!stale(&s.dirs));
}

#[test]
fn new_names_get_a_suffix() {
    let s = setup();
    let first = add_bytes(MINE.as_bytes(), &s.dirs).unwrap();
    assert_eq!(
        first,
        Added {
            slug: "mine".to_owned(),
            name: "Mine".to_owned()
        }
    );
    assert_eq!(add_bytes(MINE.as_bytes(), &s.dirs).unwrap().slug, "mine-2");
    assert_eq!(add_bytes(MINE.as_bytes(), &s.dirs).unwrap().slug, "mine-3");
    let named = |name: &str| Theme {
        name: name.to_owned(),
        ..Theme::default()
    };
    assert_eq!(save(&named("AMOLED"), None, &s.dirs).unwrap(), "amoled-2");
    assert_eq!(save(&named("夜"), None, &s.dirs).unwrap(), "theme");
    assert_eq!(
        save(&named("../Odd  Name!.."), None, &s.dirs).unwrap(),
        "odd-name"
    );
    assert_eq!(duplicate(&mine("mine"), &s.dirs).unwrap(), "mine-copy");
    let listed: Vec<String> = list(&s.dirs)
        .unwrap()
        .into_iter()
        .map(|listed| listed.id.to_string())
        .collect();
    assert_eq!(
        listed,
        [
            "builtin/amoled",
            "builtin/nightfall",
            "builtin/carbon",
            "mine/odd-name",
            "mine/amoled-2",
            "mine/mine",
            "mine/mine-2",
            "mine/mine-3",
            "mine/mine-copy",
            "mine/theme",
        ]
    );
    let edited = Theme {
        name: "Mine, edited".to_owned(),
        ..Theme::default()
    };
    assert_eq!(save(&edited, Some("mine"), &s.dirs).unwrap(), "mine");
    assert_eq!(
        save(&edited, Some("absent"), &s.dirs),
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
fn pasted_theme_with_wallpaper_is_split_into_the_store() {
    let s = setup();
    let added = add_bytes(&with_wallpaper("Paper"), &s.dirs).unwrap();
    let saved =
        fs::read_to_string(store(&s.dirs).join(format!("{}.theme.toml", added.slug))).unwrap();
    assert!(!saved.contains("data"), "{saved}");
    let sha = sha_of(&s.dirs, &added.slug);
    let path = image_path(&sha, &s.dirs).unwrap();
    assert_eq!(
        path,
        store(&s.dirs).join(WALLPAPERS).join(format!("{sha}.png"))
    );
    assert_eq!(fs::read(path).unwrap(), PNG);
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
fn export_without_wallpaper_has_no_data() {
    let s = setup();
    let added = add_bytes(&with_wallpaper("Paper"), &s.dirs).unwrap();
    let exported = export(&mine(&added.slug), &s.dirs, false).unwrap();
    assert!(!exported.contains("data"), "{exported}");
    assert_eq!(parse(exported.as_bytes()).unwrap().wallpaper, None);
    let built_in = export(&Id::BuiltIn("nightfall"), &s.dirs, true).unwrap();
    assert_eq!(parse(built_in.as_bytes()).unwrap().name, "Nightfall");
    assert_eq!(
        export(&mine("absent"), &s.dirs, true),
        Err(StoreError::Missing)
    );
}

#[test]
fn css_file_and_css_link_are_refused_as_vencord() {
    let s = setup();
    let css = s.dirs.home.join("midnight.theme.css");
    fs::write(&css, MINE).unwrap();
    for path in [css, s.dirs.home.join("absent.CSS")] {
        assert_eq!(add_file(&path, &s.dirs), Err(StoreError::Vencord));
    }
    for url in [
        "https://a.dev/midnight.theme.css",
        "https://a.dev/x.CSS?v=2",
        "https://a.dev/x.css#top",
        "http://a.dev/x.css",
    ] {
        assert_eq!(
            add_link(url, &s.dirs, &mut never),
            Err(StoreError::Vencord),
            "{url}"
        );
    }
    let sheet = b":root {\n  --background-primary: #000;\n}\n";
    assert_eq!(add_bytes(sheet, &s.dirs), Err(StoreError::Vencord));
    assert_eq!(
        StoreError::Vencord.to_string(),
        FormatError::Vencord.to_string()
    );
    assert!(!store(&s.dirs).exists());
}

#[test]
fn github_page_link_is_explained() {
    let s = setup();
    for url in [
        "https://github.com/owner/repo/blob/main/night.theme.toml",
        "https://www.github.com/owner/repo/blob/main/x.theme.toml?plain=1",
    ] {
        assert_eq!(
            add_link(url, &s.dirs, &mut never),
            Err(StoreError::GitHubPage),
            "{url}"
        );
    }
    let mut served = Vec::new();
    let added = add_link(
        " https://raw.githubusercontent.com/owner/repo/main/mine.theme.toml#x ",
        &s.dirs,
        &mut |url: &str| {
            served.push(url.to_owned());
            Ok(MINE.as_bytes().to_vec())
        },
    )
    .unwrap();
    assert_eq!(added.slug, "mine");
    assert_eq!(
        served,
        ["https://raw.githubusercontent.com/owner/repo/main/mine.theme.toml"]
    );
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

fn swollen() -> String {
    let mut text = String::from("plumecord-theme = 1\nname = \"Big\"\nx = [1");
    while text.len() < MAX_TEXT - 64 {
        text.push_str(",1");
    }
    text.push_str("]\n");
    text
}

#[test]
fn theme_that_grows_past_the_cap_is_refused_at_save() {
    let s = setup();
    let text = swollen();
    assert!(parse(text.as_bytes()).is_ok());
    assert_eq!(
        add_bytes(text.as_bytes(), &s.dirs),
        Err(StoreError::TooLarge)
    );
    let saved = files(&store(&s.dirs));
    assert!(
        !saved.iter().any(|name| name.ends_with(".theme.toml")),
        "{saved:?}"
    );
    let mut pictured = parse(text.as_bytes()).unwrap();
    pictured.wallpaper = Some(Wallpaper {
        data: Some(PNG.to_vec()),
        ..Wallpaper::default()
    });
    assert_eq!(save(&pictured, None, &s.dirs), Err(StoreError::TooLarge));
    assert_eq!(
        files(&store(&s.dirs).join(WALLPAPERS)),
        Vec::<String>::new()
    );
}

#[test]
fn export_file_lands_in_the_shared_folder() {
    let s = setup();
    let added = add_bytes(MINE.as_bytes(), &s.dirs).unwrap();
    let path = export_file(&mine(&added.slug), &s.dirs, false).unwrap();
    assert_eq!(
        path,
        s.dirs.home.join(DIR).join(SHARED).join("mine.theme.toml")
    );
    let text = fs::read(&path).unwrap();
    assert_eq!(parse(&text).unwrap().name, "Mine");
    assert_eq!(list(&s.dirs).unwrap().len(), 4);
    assert_eq!(
        export_file(&mine("absent"), &s.dirs, false),
        Err(StoreError::Missing)
    );
}

#[test]
fn export_refuses_what_import_would_refuse() {
    let s = setup();
    let mut image = PNG.to_vec();
    image.resize(MAX_IMAGE, 0);
    let theme = Theme {
        name: "Huge".to_owned(),
        wallpaper: Some(Wallpaper {
            data: Some(image.clone()),
            ..Wallpaper::default()
        }),
        ..Theme::default()
    };
    let slug = save(&theme, None, &s.dirs).unwrap();
    let exported = export(&mine(&slug), &s.dirs, true).unwrap();
    assert!(exported.len() <= MAX_FILE);
    let back = parse(exported.as_bytes()).unwrap();
    assert_eq!(back.wallpaper.unwrap().data, Some(image));
    fs::write(store(&s.dirs).join("swollen.theme.toml"), swollen()).unwrap();
    assert_eq!(
        export(&mine("swollen"), &s.dirs, false),
        Err(StoreError::TooLarge)
    );
}

#[test]
fn oversized_answer_is_refused() {
    let s = setup();
    let error = add_link("https://a.dev/big.theme.toml", &s.dirs, &mut |_: &str| {
        Ok(vec![b'#'; MAX_FILE + 1])
    });
    assert_eq!(error, Err(StoreError::Format(FormatError::TooLarge)));
    let big = s.dirs.home.join("big.theme.toml");
    fs::write(&big, vec![b'#'; MAX_FILE + 1]).unwrap();
    assert_eq!(
        add_file(&big, &s.dirs),
        Err(StoreError::Format(FormatError::TooLarge))
    );
    assert!(!store(&s.dirs).exists());
}

#[test]
fn errors_never_quote_content() {
    let s = setup();
    let secret = "SECRET-7f3a";
    let failed = add_link("https://a.dev/x.theme.toml", &s.dirs, &mut |_: &str| {
        Err(format!("500 {secret}"))
    })
    .unwrap_err();
    assert_eq!(
        failed,
        StoreError::Download {
            host: "a.dev".to_owned()
        }
    );
    assert_eq!(failed.to_string(), "Couldn't download the theme from a.dev");
    for body in [
        format!("plumecord-theme = 1\nname = \"{secret}\n"),
        format!("plumecord-theme = 9\nname = \"{secret}\"\n"),
        format!("{secret} = 1\n"),
    ] {
        let error = add_link("https://a.dev/x.theme.toml", &s.dirs, &mut |_: &str| {
            Ok(body.clone().into_bytes())
        })
        .unwrap_err();
        assert!(!error.to_string().contains(secret), "{error}");
    }
    let gif = b"GIF89a SECRET-7f3a".to_vec();
    let error = keep_image(&gif, &s.dirs).unwrap_err();
    assert!(!error.to_string().contains(secret));
}

#[test]
fn linked_or_odd_files_are_not_read() {
    let s = setup();
    let elsewhere = s.dirs.home.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("real.theme.toml"), MINE).unwrap();
    let linked = s.dirs.home.join("linked.theme.toml");
    #[cfg(unix)]
    std::os::unix::fs::symlink(elsewhere.join("real.theme.toml"), &linked).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&linked)
            .arg(&elsewhere)
            .output()
            .unwrap()
            .status
            .success()
    );
    let folder = s.dirs.home.join("folder.theme.toml");
    fs::create_dir(&folder).unwrap();
    for path in [linked, folder, s.dirs.home.join("absent.theme.toml")] {
        assert_eq!(
            add_file(&path, &s.dirs),
            Err(StoreError::Format(FormatError::NotText)),
            "{}",
            path.display()
        );
    }
    assert!(!store(&s.dirs).exists());
    assert_eq!(
        add_file(&elsewhere.join("real.theme.toml"), &s.dirs)
            .unwrap()
            .slug,
        "mine"
    );
}

#[test]
fn image_path_takes_only_hashes() {
    let s = setup();
    let sha = keep_image(PNG, &s.dirs).unwrap();
    assert_eq!(keep_image(PNG, &s.dirs).unwrap(), sha);
    assert!(image_path(&sha, &s.dirs).is_some());
    let jpeg = b"\xff\xd8\xff\xc0\0\x0b\x08\0\x01\0\x01\x01\x01\x11\0 jpeg";
    let jpeg_sha = keep_image(jpeg, &s.dirs).unwrap();
    assert!(
        image_path(&jpeg_sha, &s.dirs)
            .unwrap()
            .to_string_lossy()
            .ends_with(".jpg")
    );
    for odd in [
        sha.to_uppercase(),
        sha[..63].to_owned(),
        format!("{sha}0"),
        "../".repeat(21) + "x",
        format!("{}/x", &sha[..62]),
        "0".repeat(64),
    ] {
        assert_eq!(image_path(&odd, &s.dirs), None, "{odd}");
    }
    assert_eq!(keep_image(b"GIF89a", &s.dirs), Err(StoreError::ImageType));
    assert_eq!(keep_image(b"", &s.dirs), Err(StoreError::ImageType));
    let mut huge = PNG.to_vec();
    huge.resize(MAX_IMAGE + 1, 0);
    assert_eq!(keep_image(&huge, &s.dirs), Err(StoreError::ImageTooLarge));
    let mut wide = PNG.to_vec();
    wide[16..20].copy_from_slice(&9000_u32.to_be_bytes());
    assert_eq!(keep_image(&wide, &s.dirs), Err(StoreError::ImageTooLarge));
    assert_eq!(
        keep_image(b"\x89PNG\r\n\x1a\n then anything", &s.dirs),
        Err(StoreError::ImageType)
    );
    assert_eq!(files(&store(&s.dirs).join(WALLPAPERS)).len(), 2);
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
fn deleting_the_selected_theme_selects_nothing() {
    let s = setup();
    let added = add_bytes(MINE.as_bytes(), &s.dirs).unwrap();
    let other = add_bytes(MINE.as_bytes(), &s.dirs).unwrap();
    select(Some(&mine(&added.slug)), &s.dirs, &none).unwrap();
    set_look(&accent(RED), &s.dirs, &none).unwrap();
    delete(&other.slug, &s.dirs).unwrap();
    assert_eq!(state(&s.dirs).theme, Some(mine(&added.slug)));
    assert_eq!(
        look(&s.dirs).unwrap().colors.get("palette.accent"),
        Some(&RED)
    );
    delete(&added.slug, &s.dirs).unwrap();
    assert_eq!(state(&s.dirs).theme, None);
    assert!(look(&s.dirs).unwrap().colors.is_empty());
    assert_eq!(delete(&added.slug, &s.dirs), Err(StoreError::Missing));
    assert_eq!(list(&s.dirs).unwrap().len(), 3);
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

#[test]
fn name_clash_in_themes_old_gets_a_suffix() {
    let s = setup();
    legacy(&s);
    let old_dir = s.dirs.home.join(OLD);
    fs::create_dir_all(&old_dir).unwrap();
    fs::write(old_dir.join("midnight.theme.css"), "older").unwrap();
    fs::write(old_dir.join("midnight-2.theme.css"), "older two").unwrap();
    fs::write(old_dir.join("theme-sources.json"), "older sources").unwrap();
    assert_eq!(migrate(&s.dirs, None).moved, 3);
    assert_eq!(
        fs::read_to_string(old_dir.join("midnight.theme.css")).unwrap(),
        "older"
    );
    assert_eq!(
        fs::read_to_string(old_dir.join("midnight-2.theme.css")).unwrap(),
        "older two"
    );
    assert!(
        fs::read_to_string(old_dir.join("midnight-3.theme.css"))
            .unwrap()
            .contains("@name Midnight")
    );
    assert_eq!(
        fs::read_to_string(old_dir.join("theme-sources.json")).unwrap(),
        "older sources"
    );
    assert!(
        fs::read_to_string(old_dir.join("theme-sources-2.json"))
            .unwrap()
            .contains("midnight")
    );
}

#[test]
fn active_old_theme_is_reported() {
    let s = setup();
    legacy(&s);
    assert!(migrate(&s.dirs, Some("hand.theme.css")).active_was_old);
    let ours = setup();
    legacy(&ours);
    assert!(!migrate(&ours.dirs, Some("plumecord-active.theme.css")).active_was_old);
    let missing = setup();
    assert!(!migrate(&missing.dirs, Some("gone.theme.css")).active_was_old);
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
fn linked_themes_folder_stops_the_migration() {
    let s = setup();
    legacy(&s);
    let elsewhere = s.dirs.home.join("elsewhere");
    fs::rename(&s.dirs.themes, &elsewhere).unwrap();
    junction(&s.dirs.themes, &elsewhere);
    let before = files(&elsewhere);
    assert!(!migrate(&s.dirs, Some("hand.theme.css")).active_was_old);
    assert_eq!(files(&elsewhere), before);
    assert_eq!(files(&s.dirs.home.join(OLD)), ["theme-sources.json"]);
    assert!(!store(&s.dirs).join(MIGRATED).exists());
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
fn stale_active_file_is_detected() {
    let s = setup();
    select(Some(&Id::BuiltIn("amoled")), &s.dirs, &none).unwrap();
    assert!(!stale(&s.dirs));
    let active = s.dirs.themes.join(ACTIVE);
    let css = fs::read_to_string(&active).unwrap();
    let (_, _, sha) = header(&css).unwrap();
    fs::write(
        &active,
        css.replace(
            &format!("@plumecord {FORMAT} {COMPILER} "),
            &format!("@plumecord {FORMAT} {} ", COMPILER - 1),
        ),
    )
    .unwrap();
    assert!(stale(&s.dirs));
    compile_active(&s.dirs, &none).unwrap();
    assert!(!stale(&s.dirs));
    fs::write(
        store(&s.dirs).join(LOOK),
        "plumecord-theme = 1\n[palette]\naccent = \"#ff0000\"\n",
    )
    .unwrap();
    assert!(stale(&s.dirs));
    compile_active(&s.dirs, &none).unwrap();
    assert!(!stale(&s.dirs));
    assert_ne!(
        header(&fs::read_to_string(&active).unwrap()).unwrap().2,
        sha
    );
    fs::remove_file(&active).unwrap();
    assert!(stale(&s.dirs));
}

#[test]
fn link_checks_live_in_link() {
    assert_eq!(
        allowed("https://Themes.Example.com:443/x?y"),
        Ok("themes.example.com".to_owned())
    );
    assert_eq!(allowed("http://a.dev/x"), Err(Refused::NotHttps));
    assert_eq!(allowed("https://10.0.0.1/x"), Err(Refused::Local));
    assert_eq!(allowed("https://a.dev/\u{0}"), Err(Refused::Malformed));
    assert_eq!(allowed("https://localhost/x"), Err(Refused::Local));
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
fn a_look_that_cannot_be_read_blocks_the_delete_of_the_selected_theme() {
    let s = setup();
    let picked = add_bytes(MINE.as_bytes(), &s.dirs).unwrap().slug;
    let other = add_bytes(MINE.as_bytes(), &s.dirs).unwrap().slug;
    select(Some(&mine(&picked)), &s.dirs, &none).unwrap();
    fs::create_dir_all(store(&s.dirs).join(LOOK)).unwrap();
    assert_eq!(delete(&picked, &s.dirs), Err(StoreError::Unreadable));
    assert!(
        store(&s.dirs)
            .join(format!("{picked}.theme.toml"))
            .is_file()
    );
    assert_eq!(state(&s.dirs).theme, Some(mine(&picked)));
    delete(&other, &s.dirs).unwrap();
}

#[test]
fn broken_themes_are_named_with_their_reason() {
    let s = setup();
    add_bytes(MINE.as_bytes(), &s.dirs).unwrap();
    for (file, text) in [
        ("torn.theme.toml", "plumecord-theme = 1\nname = \"To"),
        (
            "newer.theme.toml",
            "plumecord-theme = 99\nname = \"Newer\"\n",
        ),
        ("My Theme.theme.toml", MINE),
        ("notes.txt", "not a theme"),
    ] {
        fs::write(store(&s.dirs).join(file), text).unwrap();
    }
    let found = broken(&s.dirs);
    let files: Vec<&str> = found.iter().map(|broken| broken.file.as_str()).collect();
    assert_eq!(
        files,
        ["My Theme.theme.toml", "newer.theme.toml", "torn.theme.toml"]
    );
    assert!(found[0].why.contains("name"), "{found:?}");
    assert!(found[1].why.contains("newer"), "{found:?}");
    assert!(found[2].why.contains("damaged near line"), "{found:?}");
    assert_eq!(list(&s.dirs).unwrap().len(), 4);
    assert!(store(&s.dirs).join("torn.theme.toml").exists());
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

#[test]
fn a_dropped_draft_picture_goes_unless_something_names_it() {
    let s = setup();
    let sha = keep_image(PNG, &s.dirs).unwrap();
    let mut theme = accent(RED);
    theme.wallpaper = Some(Wallpaper {
        image: Some(sha.clone()),
        ..Wallpaper::default()
    });
    let slug = save(&theme, None, &s.dirs).unwrap();
    forget_image(&sha, &s.dirs);
    assert!(image_path(&sha, &s.dirs).is_some());
    fs::remove_file(store(&s.dirs).join(format!("{slug}.theme.toml"))).unwrap();
    forget_image(&sha, &s.dirs);
    assert_eq!(image_path(&sha, &s.dirs), None);
}

#[test]
fn a_draft_too_large_to_save_keeps_its_picture() {
    let s = setup();
    let sha = keep_image(PNG, &s.dirs).unwrap();
    let mut theme = parse(swollen().as_bytes()).unwrap();
    theme.wallpaper = Some(Wallpaper {
        image: Some(sha.clone()),
        ..Wallpaper::default()
    });
    assert_eq!(save(&theme, None, &s.dirs), Err(StoreError::TooLarge));
    assert!(image_path(&sha, &s.dirs).is_some());
}

#[test]
fn own_themes_move_without_their_pictures() {
    let old = setup();
    let slug = add_bytes(&with_wallpaper("Beach"), &old.dirs).unwrap().slug;
    let id = Id::Mine(slug);
    select(Some(&id), &old.dirs, &none).unwrap();
    let taken = carried(&old.dirs);
    assert_eq!(taken.own.len(), 1);
    assert_eq!(taken.chosen.as_ref(), taken.own.first());
    assert!(!taken.own[0].contains("[wallpaper"), "{}", taken.own[0]);

    let new = setup();
    assert!(untouched(&new.dirs));
    assert_eq!(missing(&taken, &new.dirs), ["Beach"]);
    let brought = bring(&taken, true, &new.dirs, &none);
    assert_eq!(brought.added, 1, "the chosen one is not added twice");
    assert_eq!(state(&new.dirs).theme, brought.chosen);
    assert!(brought.chosen.is_some());
    assert_eq!(current(&new.dirs).unwrap().name, "Beach");
    assert_eq!(missing(&taken, &new.dirs), Vec::<String>::new());
    assert_eq!(bring(&taken, true, &new.dirs, &none), Brought::default());
}

#[test]
fn a_changed_theme_moves_as_a_theme_of_its_own() {
    let old = setup();
    select(Some(&first()), &old.dirs, &none).unwrap();
    assert!(carried(&old.dirs).chosen.unwrap().starts_with("builtin/"));
    set_look(&accent(RED), &old.dirs, &none).unwrap();
    let taken = carried(&old.dirs);
    assert_eq!(taken.own, [""; 0]);
    let new = setup();
    let brought = bring(&taken, true, &new.dirs, &none);
    assert_eq!(brought.added, 1);
    let theme = current(&new.dirs).unwrap();
    assert!(theme.name.ends_with(" (mine)"), "{}", theme.name);
    assert_eq!(theme.colors["palette.accent"], RED);
}

fn first() -> Id {
    list(&setup().dirs).unwrap().swap_remove(0).id
}

#[test]
fn a_theme_that_is_in_use_stays() {
    let old = setup();
    select(Some(&first()), &old.dirs, &none).unwrap();
    let taken = carried(&old.dirs);
    let new = setup();
    set_look(&accent(RED), &new.dirs, &none).unwrap();
    assert_eq!(bring(&taken, true, &new.dirs, &none).chosen, None);
    assert_eq!(look(&new.dirs).unwrap().colors, accent(RED).colors);
    let untouched = setup();
    assert_eq!(bring(&taken, false, &untouched.dirs, &none).chosen, None);
    let broken = Carried {
        own: vec!["not a theme".to_owned()],
        chosen: Some("mine/../../else".to_owned()),
    };
    assert_eq!(
        bring(&broken, true, &untouched.dirs, &none),
        Brought::default()
    );
}
