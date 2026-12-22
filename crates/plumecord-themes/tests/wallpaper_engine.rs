use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_themes::store::{Dirs, image_path, keep_image};
use plumecord_themes::wallpaper::{ImageError, moves, soft};
use plumecord_themes::wallpaper_engine::{APP, MAX_PROJECT, Offer, folders, item, libraries, scan};

const NONE: [PathBuf; 0] = [];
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

#[test]
fn library_folders_are_read_from_the_vdf() {
    let text = String::from_utf8(fixture("libraryfolders.vdf")).unwrap();
    assert_eq!(
        libraries(&text),
        vec![
            PathBuf::from("C:\\Program Files (x86)\\Steam"),
            PathBuf::from("D:\\SteamLibrary"),
        ]
    );
    assert_eq!(libraries(""), NONE);
    assert_eq!(libraries("}}}} \"path\" \"x\""), NONE);
    assert_eq!(libraries(&"{".repeat(100_000)), NONE);
    assert_eq!(libraries("\"a\" { \"b\" { \"path\""), NONE);
    let many = (0..100).fold(String::new(), |mut text, n| {
        let _ = write!(text, "\"{n}\" {{ \"path\" \"L{n}\" }}");
        text
    });
    assert_eq!(
        libraries(&format!("\"libraryfolders\" {{ {many} }}")).len(),
        32
    );
}

#[test]
fn project_files_decide_what_is_offered() {
    let folder = Path::new("item");
    let read = |name: &str| item(7, folder, &fixture(name));
    let video = read("video-gif.json").unwrap();
    assert_eq!(
        (video.title.as_str(), video.offer),
        ("Neon rain", Offer::Preview)
    );
    let later = read("video-jpg.json").unwrap();
    assert_eq!(later.offer, Offer::Later);
    for never in [
        "scene.json",
        "web.json",
        "application.json",
        "preset.json",
        "broken.json",
    ] {
        assert_eq!(read(never), None, "{never}");
    }
    let image = read("image-bom.json").unwrap();
    assert_eq!(
        (image.title.as_str(), image.offer),
        ("Pixel cat", Offer::Image)
    );
    for escape in ["traversal.json", "absolute.json"] {
        assert_eq!(read(escape).unwrap().offer, Offer::Later, "{escape}");
    }
    let untitled = read("untitled.json").unwrap();
    assert_eq!(
        (untitled.title.as_str(), untitled.offer),
        ("Workshop item 7", Offer::Preview)
    );
    let mut huge = fixture("video-gif.json");
    huge.resize(MAX_PROJECT + 1, b' ');
    assert_eq!(item(7, folder, &huge), None);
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
    let bytes = items[0].bytes().unwrap();
    assert!(moves(&bytes));
    let sha = keep_image(&bytes, &dirs).unwrap();
    let kept = image_path(&sha, &dirs).unwrap();
    assert!(kept.starts_with(&dirs.home));
    assert_eq!(kept.extension().unwrap(), "gif");
    assert_eq!(items[1].bytes(), Err(ImageError::Missing));
    assert_eq!(items[3].bytes(), Err(ImageError::Missing));
    assert_eq!(fs::read(one.join("100/preview.gif")).unwrap(), moving);
    assert_eq!(scan(&[]), Vec::new());
}

fn sized_gif(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, width, height, &[]).unwrap();
        encoder
            .write_frame(&gif::Frame {
                width,
                height,
                palette: Some(vec![9, 9, 9]),
                buffer: vec![0; usize::from(width) * usize::from(height)].into(),
                ..gif::Frame::default()
            })
            .unwrap();
    }
    bytes
}

#[test]
fn the_largest_listed_picture_is_offered_with_its_size() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("300");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("still.gif"), sized_gif(64, 36)).unwrap();
    fs::write(folder.join("preview.gif"), sized_gif(400, 300)).unwrap();
    let project = |file: &str, preview: &str| {
        format!(r#"{{"type":"video","title":"Both","file":"{file}","preview":"{preview}"}}"#)
    };
    let both = item(300, &folder, project("still.gif", "preview.gif").as_bytes()).unwrap();
    assert_eq!((both.offer, both.size), (Offer::Preview, Some((400, 300))));
    assert_eq!(both.bytes().unwrap(), sized_gif(400, 300));
    let swapped = item(300, &folder, project("preview.gif", "still.gif").as_bytes()).unwrap();
    assert_eq!(
        (swapped.offer, swapped.size),
        (Offer::Image, Some((400, 300)))
    );
    let gone = item(300, &folder, project("lost.png", "lost.gif").as_bytes()).unwrap();
    assert_eq!((gone.offer, gone.size), (Offer::Image, None));
    fs::write(folder.join("junk.gif"), b"GIF89a").unwrap();
    let junk = item(300, &folder, project("junk.gif", "still.gif").as_bytes()).unwrap();
    assert_eq!((junk.offer, junk.size), (Offer::Preview, Some((64, 36))));
    assert!(soft(both.size.unwrap(), (1920, 1080)));
    assert!(!soft((1920, 1080), (1920, 1080)));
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

fn mp4(size: (u32, u32)) -> Vec<u8> {
    let bx = |kind: &[u8; 4], body: &[u8]| {
        [
            &u32::try_from(body.len() + 8).unwrap().to_be_bytes()[..],
            kind,
            body,
        ]
        .concat()
    };
    let mut tkhd = vec![0; 76];
    tkhd.extend_from_slice(&(size.0 << 16).to_be_bytes());
    tkhd.extend_from_slice(&(size.1 << 16).to_be_bytes());
    let hdlr = [&[0; 8][..], b"vide", &[0; 13]].concat();
    let trak = bx(
        b"trak",
        &[bx(b"tkhd", &tkhd), bx(b"mdia", &bx(b"hdlr", &hdlr))].concat(),
    );
    [
        bx(b"ftyp", b"isom\0\0\0\0mp41"),
        bx(b"mdat", &[0; 32]),
        bx(b"moov", &trak),
    ]
    .concat()
}

#[test]
fn video_items_with_a_readable_file_offer_a_still() {
    let temp = tempfile::tempdir().unwrap();
    let moving = gif();
    let big = mp4((3840, 2160));
    put(
        temp.path(),
        "1",
        "video-gif.json",
        &[("rain.mp4", &big), ("preview.gif", &moving)],
    );
    put(
        temp.path(),
        "2",
        "video-jpg.json",
        &[("ocean.mp4", &big), ("preview.jpg", b"\xff\xd8\xff")],
    );
    put(
        temp.path(),
        "3",
        "video-gif.json",
        &[("rain.mp4", &mp4((7680, 4320))), ("preview.gif", &moving)],
    );
    put(
        temp.path(),
        "4",
        "video-jpg.json",
        &[("ocean.mp4", b"not a video")],
    );
    put(temp.path(), "5", "image-bom.json", &[("cat.gif", &moving)]);
    let read = |id: &str, project: &str| item(1, &temp.path().join(id), &fixture(project)).unwrap();
    let rain = read("1", "video-gif.json");
    assert_eq!((rain.offer, rain.size), (Offer::Still, Some((3840, 2160))));
    assert_eq!(rain.video(), Some(temp.path().join("1").join("rain.mp4")));
    assert_eq!(rain.bytes(), Err(ImageError::Missing));
    let ocean = read("2", "video-jpg.json");
    assert_eq!(
        (ocean.offer, ocean.size),
        (Offer::Still, Some((3840, 2160)))
    );
    let huge = read("3", "video-gif.json");
    assert_eq!((huge.offer, huge.video()), (Offer::Preview, None));
    let junk = read("4", "video-jpg.json");
    assert_eq!(
        (junk.offer, junk.size, junk.video()),
        (Offer::Later, None, None)
    );
    assert_eq!(read("5", "image-bom.json").video(), None);
    fs::remove_dir_all(temp.path().join("2")).unwrap();
    assert_eq!(ocean.video(), None);
    assert_eq!(fs::read(temp.path().join("1/rain.mp4")).unwrap(), big);
}

#[test]
fn a_video_is_kept_by_its_path_and_goes_with_its_last_theme() {
    use plumecord_themes::store::{self, Id, StoreError, keep_video, shareable, video_of};
    use plumecord_themes::theme::{Theme, Wallpaper};

    let home = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        home: home.path().join("home"),
        themes: home.path().join("themes"),
    };
    let video = home.path().join("my film ä.mp4");
    fs::write(&video, b"the video").unwrap();
    let sha = keep_video(&gif(), &video, &dirs).unwrap();
    assert_eq!(video_of(&sha, &dirs).as_deref(), Some(video.as_path()));
    assert!(!shareable(&sha, &dirs));
    let theme = Theme {
        name: "Moving".to_owned(),
        wallpaper: Some(Wallpaper {
            image: Some(sha.clone()),
            video: true,
            ..Wallpaper::default()
        }),
        ..Theme::default()
    };
    let slug = store::save(&theme, None, &dirs).unwrap();
    let shared = store::export(&Id::Mine(slug.clone()), &dirs, true).unwrap();
    assert!(!shared.contains("film") && !shared.contains("wallpaper"));
    store::delete(&slug, &dirs).unwrap();
    assert_eq!(video_of(&sha, &dirs), None);
    assert_eq!(fs::read(&video).unwrap(), b"the video");
    assert_eq!(
        keep_video(&gif(), std::path::Path::new("film.mp4"), &dirs),
        Err(StoreError::VideoPath)
    );
    assert_eq!(video_of("../film", &dirs), None);
}
