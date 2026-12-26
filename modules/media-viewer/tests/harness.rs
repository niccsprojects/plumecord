use phoenix_runtime::{Tweak, links::Link};
use plugin_harness::{App, Event, Message, scenario};

scenario!(files_are_saved_only_with_their_toggle, |app| {
    app.setting("DirectFileDownload").switch(true);
    assert_eq!(app.tweaks(), [Tweak::Link(Link::SaveFiles)]);
    app.setting("DirectFileDownload").switch(false);
    assert_eq!(app.tweaks(), []);

    app.refuse("save-linked-files");
    app.setting("DirectFileDownload").switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.stored().contains("so files open in your browser"));
});

scenario!(missing_mosaic_keeps_the_rest, |app| {
    app.refuse("no-mosaic");
    for toggle in ["NoMosaic", "ImageLink", "FixImagesQuality"] {
        app.setting(toggle).switch(true);
    }
    assert_eq!(app.tweaks(), [Tweak::KeepImageLinks, Tweak::OriginalImages]);
    assert!(app.running());
    let stored = app.stored();
    assert!(stored.contains("the image grid of messages was not found"));
    assert!(!stored.contains("the rule that hides image links was not found"));
});

const ZIP: &str = "https://cdn.discordapp.com/attachments/";
const PREVIEW: &str = "Preview ZIP";
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const HELLOS: &[u8] = &[203, 72, 205, 201, 201, 87, 200, 64, 39, 1];

struct Packed<'a> {
    name: &'a str,
    method: u16,
    bytes: &'a [u8],
    size: usize,
}

fn stored<'a>(name: &'a str, bytes: &'a [u8]) -> Packed<'a> {
    Packed {
        name,
        method: STORED,
        bytes,
        size: bytes.len(),
    }
}

fn pack(files: &[Packed<'_>]) -> Vec<u8> {
    let word = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    let short = |value: usize| u16::try_from(value).unwrap().to_le_bytes();
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for file in files {
        let sizes = [word(file.bytes.len()), word(file.size)].concat();
        let start = word(out.len());
        out.extend(b"PK\x03\x04\x14\0\0\0");
        out.extend(file.method.to_le_bytes());
        out.extend([0; 8]);
        out.extend(&sizes);
        out.extend(short(file.name.len()));
        out.extend([0; 2]);
        out.extend(file.name.as_bytes());
        out.extend(file.bytes);

        list.extend(b"PK\x01\x02\x14\0\x14\0\0\0");
        list.extend(file.method.to_le_bytes());
        list.extend([0; 8]);
        list.extend(&sizes);
        list.extend(short(file.name.len()));
        list.extend([0; 12]);
        list.extend(start);
        list.extend(file.name.as_bytes());
    }
    let start = out.len();
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(short(files.len()));
    out.extend(short(files.len()));
    out.extend(word(list.len()));
    out.extend(word(start));
    out.extend([0; 2]);
    out
}

fn press(app: &App) {
    app.action_labeled(PREVIEW)
        .press_in_file(&Message::new(9).file("notes.zip"), 0);
}

fn texts(app: &App) -> Vec<String> {
    app.page().texts().into_iter().map(str::to_owned).collect()
}

fn unfolded(app: &App, answer: &[u8]) -> Vec<String> {
    app.web_bytes(ZIP, 200, answer);
    if app.unfolded().is_some() {
        press(app);
    }
    press(app);
    texts(app)
}

fn follow(app: &App, label: &str) {
    let page = app.page();
    let at = page.buttons().iter().position(|button| *button == label);
    page.press(at.unwrap_or_else(|| panic!("no link {label} in {:?}", page.buttons())));
}

scenario!(text_file_opens_and_is_copied, |app| {
    app.setting("ZipPreview").switch(true);
    let files = [
        Packed {
            name: "docs/hello.md",
            method: DEFLATED,
            bytes: HELLOS,
            size: 23,
        },
        stored("plain.txt", b"one\ntwo"),
    ];
    let moved = [b"MZ stub".as_slice(), &pack(&files)].concat();
    for zip in [pack(&files), moved] {
        app.restart();
        unfolded(app, &zip);
        follow(app, "plain.txt");
        assert_eq!(app.page().title(), "plain.txt");
        assert_eq!(texts(app), ["one\ntwo"]);
        follow(app, "Copy");
        assert_eq!(app.copied().last().map(String::as_str), Some("one\ntwo"));
        app.page().dismiss();
    }
});

scenario!(picture_opens_and_is_saved, |app| {
    app.setting("ZipPreview").switch(true);
    let png = b"\x89PNG\r\n\x1a\nrest".as_slice();
    let files = [stored("a/cat.png", png), stored("a/fake.png", b"<svg/>")];
    unfolded(app, &pack(&files));
    follow(app, "a/");
    follow(app, "fake.png");
    assert_eq!(app.toasts(), ["This file could not be opened"]);

    follow(app, "cat.png");
    let page = app.page();
    assert_eq!(
        (page.title(), page.buttons()),
        ("cat.png", vec!["Download"])
    );
    let pictures = page.images();
    assert_eq!(pictures.len(), 1);
    assert_eq!(
        phoenix_runtime::own_urls::picture(pictures[0]).as_deref(),
        Some(png)
    );

    let path = std::env::temp_dir().join(format!("{}-cat.png", std::process::id()));
    app.save_to(Some(&path));
    follow(app, "Download");
    assert_eq!(std::fs::read(&path).expect("the saved picture"), png);
    let _ = std::fs::remove_file(path);
    assert_eq!(app.fetched().len(), 1, "only the zip was loaded");
    app.page().dismiss();
});

scenario!(file_larger_than_it_says_does_not_open, |app| {
    app.setting("ZipPreview").switch(true);
    let bomb = Packed {
        name: "hello.md",
        method: DEFLATED,
        bytes: HELLOS,
        size: 4,
    };
    unfolded(app, &pack(&[bomb]));
    follow(app, "hello.md");
    assert_eq!(app.toasts(), ["This file could not be opened"]);
    assert!(app.running());
});

scenario!(zip_download_stops_at_the_cap, |app| {
    app.setting("ZipPreview").switch(true);
    let past = vec![0; (50 << 20) + 2];
    assert_eq!(unfolded(app, &past), ["This zip is larger than 50 MB"]);
    assert_eq!(unfolded(app, &past[1..]), ["This zip is larger than 50 MB"]);
    assert_eq!(unfolded(app, &past[2..]), ["This is not a zip file"]);
    assert!(app.running());
});

const TENOR: &str = "https://tenor.com/view/happy-cat-gif-123";

fn gifs(id: u64) -> Message {
    Message::new(id)
        .file("party_parrot.gif")
        .file("own.gif")
        .described("my own words")
        .file("photo.png")
        .gif(TENOR)
}

const DESCRIBED: [&str; 4] = ["GIF - party parrot", "my own words", "", "GIF - happy cat"];

scenario!(gif_gets_a_description, |app| {
    app.setting("BetterGifAltText").switch(true);
    for event in [Event::MessageCreate, Event::MessageUpdate] {
        let taken = app.receive(event, &gifs(900)).unwrap();
        assert_eq!(taken.descriptions(), DESCRIBED);
    }
});
