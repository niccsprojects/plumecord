use std::fs;
use std::path::{Path, PathBuf};

use plumecord_themes::store::{Dirs, image_path, keep_image};
use plumecord_themes::video::VideoError;
use plumecord_themes::wallpaper::{ImageError, moves};
use plumecord_themes::wallpaper_engine::{APP, Offer, check, folders, item, scan};

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/wallpaper-engine"
);

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, 8, 8, &[]).unwrap();
        for color in [[200, 0, 0], [0, 200, 0]] {
            encoder
                .write_frame(&gif::Frame {
                    width: 8,
                    height: 8,
                    delay: 10,
                    palette: Some(color.to_vec()),
                    buffer: vec![0; 64].into(),
                    ..gif::Frame::default()
                })
                .unwrap();
        }
    }
    bytes
}

fn workshop(library: &Path) -> PathBuf {
    library.join("steamapps/workshop/content").join(APP)
}

fn put(folder: &Path, id: &str, project: &str, files: &[(&str, &[u8])]) {
    let dir = folder.join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("project.json"), fixture(project)).unwrap();
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes).unwrap();
    }
}

fn package(layers: usize, body: [u8; 8], picture: &[u8]) -> Vec<u8> {
    let object = "{\"image\":\"models/a.json\"}";
    let scene = format!(
        "{{\"objects\":[{{\"sound\":[]}},{}]}}",
        vec![object; layers].join(",")
    );
    let mut texture = b"TEXV0005\0TEXI0001\0".to_vec();
    texture.extend([0; 28]);
    texture.extend(body);
    texture.push(0);
    texture.extend([0; 8]);
    if body == *b"TEXB0004" {
        texture.extend([0; 4]);
    }
    texture.extend([0; 20]);
    texture.extend(u32::try_from(picture.len()).unwrap().to_le_bytes());
    texture.extend(picture);
    let files: [(&str, &[u8]); 4] = [
        ("scene.json", scene.as_bytes()),
        ("models/a.json", b"{\"material\":\"materials/a.json\"}"),
        ("materials/a.json", b"{\"passes\":[{\"textures\":[\"a\"]}]}"),
        ("materials/a.tex", &texture),
    ];
    let word = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    let mut out = word(8).to_vec();
    out.extend(b"PKGV0019");
    out.extend(word(files.len()));
    let mut at = 0;
    for (name, bytes) in &files {
        out.extend(word(name.len()));
        out.extend(name.as_bytes());
        out.extend(word(at));
        out.extend(word(bytes.len()));
        at += bytes.len();
    }
    for (_, bytes) in &files {
        out.extend(*bytes);
    }
    out
}

#[test]
fn a_scene_offers_the_picture_at_its_bottom() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("7");
    let project = b"{\"type\":\"scene\",\"title\":\"Rain\",\"preview\":\"preview.gif\"}";
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("preview.gif"), gif()).unwrap();
    let picture = gif();
    for (layers, body, offer) in [
        (1, *b"TEXB0003", Offer::Scene),
        (1, *b"TEXB0004", Offer::Scene),
        (3, *b"TEXB0003", Offer::Backdrop),
    ] {
        fs::write(dir.join("scene.pkg"), package(layers, body, &picture)).unwrap();
        let found = item(7, &dir, project).unwrap();
        assert_eq!((found.offer, found.size), (offer, Some((8, 8))));
        assert_eq!(found.bytes(), Ok(picture.clone()));
    }
    let whole = package(1, *b"TEXB0003", &picture);
    for broken in [
        &whole[..whole.len() - 1],
        &whole[..40],
        &package(1, *b"TEXB0002", &picture)[..],
        &package(1, *b"TEXB0003", b"raw pixels")[..],
        &package(0, *b"TEXB0003", &picture)[..],
        &[0xff; 64][..],
        &whole[..0],
    ] {
        fs::write(dir.join("scene.pkg"), broken).unwrap();
        let found = item(7, &dir, project).unwrap();
        assert_eq!((found.offer, found.size), (Offer::Live, None));
        assert_eq!(found.bytes(), Err(ImageError::Missing));
    }
    let dirs = Dirs {
        home: temp.path().join("home"),
        themes: temp.path().join("themes"),
    };
    fs::write(dir.join("scene.pkg"), whole).unwrap();
    let small = item(7, &dir, project).unwrap().glance(&dirs, &[]).unwrap();
    assert!(small.path.starts_with(dirs.cache()) && small.strip.is_none());
}

#[test]
fn an_item_that_became_a_program_is_not_opened() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("431960/7/project.json");
    fs::create_dir_all(project.parent().unwrap()).unwrap();
    for (kind, opens) in [
        ("scene", Ok(())),
        ("Web", Ok(())),
        ("application", Err(VideoError::Program)),
    ] {
        fs::write(&project, format!("{{\"type\":\"{kind}\"}}")).unwrap();
        assert_eq!(check(&project), opens, "{kind}");
    }
}

#[test]
fn scan_lists_items_read_only_and_copies_through_intake() {
    let temp = tempfile::tempdir().unwrap();
    let steam = temp.path().join("Steam");
    let second = temp.path().join("Library Two");
    let vdf = format!(
        "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
        steam.display().to_string().replace('\\', "\\\\"),
        second.display().to_string().replace('\\', "\\\\"),
    );
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::write(steam.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
    let one = workshop(&steam);
    let two = workshop(&second);
    let moving = gif();
    put(&one, "100", "video-gif.json", &[("preview.gif", &moving)]);
    put(&one, "101", "scene.json", &[("preview.gif", &moving)]);
    put(
        &one,
        "102",
        "video-jpg.json",
        &[("preview.jpg", b"\xff\xd8\xff")],
    );
    put(&two, "200", "image-bom.json", &[("cat.gif", &moving)]);
    put(&two, "201", "web.json", &[]);
    put(
        &two,
        "not-an-id",
        "video-gif.json",
        &[("preview.gif", &moving)],
    );
    put(&two, "202", "video-gif.json", &[]);
    fs::write(two.join("203"), b"a file").unwrap();
    let found = folders(&[steam.clone(), steam, temp.path().join("none")]);
    assert_eq!(found, vec![one.clone(), two]);
    let items = scan(&found);
    let listed: Vec<(u64, Offer)> = items.iter().map(|item| (item.id, item.offer)).collect();
    assert_eq!(
        listed,
        vec![
            (201, Offer::Live),
            (101, Offer::Live),
            (100, Offer::Preview),
            (202, Offer::Preview),
            (200, Offer::Image),
            (102, Offer::Later),
        ]
    );
    let dirs = Dirs {
        home: temp.path().join("home"),
        themes: temp.path().join("themes"),
    };
    fs::create_dir_all(&dirs.home).unwrap();
    let bytes = items[2].bytes().unwrap();
    assert!(moves(&bytes));
    let sha = keep_image(&bytes, &dirs).unwrap();
    let kept = image_path(&sha, &dirs).unwrap();
    assert!(kept.starts_with(&dirs.home));
    assert_eq!(kept.extension().unwrap(), "gif");
    assert_eq!(items[3].bytes(), Err(ImageError::Missing));
    assert_eq!(items[5].bytes(), Err(ImageError::Missing));
    assert_eq!(fs::read(one.join("100/preview.gif")).unwrap(), moving);
}

#[test]
fn local_images_never_leave_in_an_export() {
    use plumecord_themes::store::{self, Id, keep_local_image, shareable};
    use plumecord_themes::theme::{Theme, Wallpaper};
    let temp = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        home: temp.path().join("home"),
        themes: temp.path().join("themes"),
    };
    fs::create_dir_all(&dirs.home).unwrap();
    fs::create_dir_all(&dirs.themes).unwrap();
    let sha = keep_local_image(&gif(), &dirs).unwrap();
    assert!(!shareable(&sha, &dirs));
    let theme = Theme {
        name: "Rain".to_owned(),
        wallpaper: Some(Wallpaper {
            image: Some(sha.clone()),
            ..Wallpaper::default()
        }),
        ..Theme::default()
    };
    let slug = store::save(&theme, None, &dirs).unwrap();
    let text = store::export(&Id::Mine(slug), &dirs, true).unwrap();
    assert!(!text.contains("[wallpaper]"));
    assert!(!text.contains(&sha));
    assert!(image_path(&sha, &dirs).is_some());
}
