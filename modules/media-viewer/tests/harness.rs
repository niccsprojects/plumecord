use phoenix_runtime::{MenuTarget, Tweak, links::Link};
use plugin_harness::{App, Event, Message, Read, Received, scenario};

const TOGGLES: [&str; 6] = [
    "DirectFileDownload",
    "NoMosaic",
    "ImageLink",
    "FixImagesQuality",
    "ImageFilename",
    "VoiceDownload",
];
const VOICE_ROW: &str = "Download voice message";

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
});

scenario!(no_mosaic_holds_its_switch, |app| {
    app.setting("inlineVideo").switch(false);
    app.setting("NoMosaic").switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoMosaic]);
});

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

scenario!(inline_video_follows_its_setting, |app| {
    app.setting("NoMosaic").switch(true);
    assert_eq!(app.tweaks(), [Tweak::InlineVideo, Tweak::NoMosaic]);

    app.setting("inlineVideo").switch(false);
    assert_eq!(app.tweaks(), [Tweak::NoMosaic]);
});

scenario!(original_images_in_chat_follows_its_setting, |app| {
    app.setting("FixImagesQuality").switch(true);
    assert_eq!(app.tweaks(), [Tweak::OriginalImages]);

    app.setting("originalImagesInChat").switch(true);
    assert_eq!(
        app.tweaks(),
        [Tweak::OriginalImages, Tweak::OriginalImagesInChat]
    );
});

scenario!(filename_switch_follows_full_url_setting, |app| {
    app.setting("ImageFilename").switch(true);
    assert_eq!(app.tweaks(), [Tweak::ImageFilename]);

    app.setting("showFullUrl").switch(true);
    assert_eq!(app.tweaks(), [Tweak::ImageFilename, Tweak::ImageFullUrl]);
});

scenario!(extras_wait_for_their_toggle, |app| {
    app.setting("originalImagesInChat").switch(true);
    app.setting("showFullUrl").switch(true);
    app.setting("inlineVideo").switch(true);
    assert_eq!(app.tweaks(), []);
});

scenario!(turning_off_lets_go, |app| {
    for toggle in TOGGLES {
        app.setting(toggle).switch(true);
    }
    app.setting("originalImagesInChat").switch(true);
    app.setting("showFullUrl").switch(true);
    for toggle in TOGGLES {
        app.setting(toggle).switch(false);
    }
    assert_eq!(app.tweaks(), []);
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

scenario!(voice_button_needs_no_menu_row, |app| {
    app.setting("VoiceDownload").switch(true);
    assert_eq!(app.tweaks(), [Tweak::VoiceDownload]);
    assert!(!app.has_menu_row(MenuTarget::Message, VOICE_ROW));
});

scenario!(missing_voice_player_falls_back_to_the_menu_row, |app| {
    app.refuse("voice-download");
    app.setting("VoiceDownload").switch(true);
    let voice = Message::new(7).voice();
    let row = app.action();

    assert_eq!(app.tweaks(), []);
    assert_eq!(row.label(), VOICE_ROW);
    assert!(row.shown_on(&voice));
    assert!(!row.shown_on(&Message::new(8).file("voice-message.ogg")));

    row.press(&voice);
    assert_eq!(
        app.opened(),
        ["https://cdn.discordapp.com/attachments/7/1/voice-message.ogg"]
    );

    app.setting("VoiceDownload").switch(false);
    assert!(!app.has_menu_row(MenuTarget::Message, VOICE_ROW));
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

fn zip(names: &[&str]) -> Vec<u8> {
    let files = names.iter().map(|name| stored(name, b"0123456789"));
    pack(&files.collect::<Vec<_>>())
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

scenario!(arrow_shows_in_zips_only, |app| {
    app.setting("ZipPreview").switch(true);
    let arrow = app.action_labeled(PREVIEW);
    assert!(arrow.is_in_files());
    assert!(!app.has_menu_row(MenuTarget::Message, PREVIEW));

    let mixed = Message::new(7)
        .file("photo.png")
        .file("Pack.ZIP")
        .sized(50 << 20)
        .file("huge.zip")
        .sized((50 << 20) + 1);
    let shown = [0, 1, 2].map(|file| arrow.shown_in_file(&mixed, file));
    assert_eq!(shown, [false, true, false]);

    app.setting("ZipPreview").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(missing_card_leaves_the_zip_preview_off, |app| {
    app.refuse("attachment-fold-1");
    app.setting("ZipPreview").switch(true);
    app.setting("VoiceDownload").switch(true);
    assert!(app.stored().contains("the file attachments were not found"));
    assert!(!app.has_menu_row(MenuTarget::Message, PREVIEW));
    assert_eq!(app.tweaks(), [Tweak::VoiceDownload]);
});

scenario!(card_unfolds_and_folds_without_loading_twice, |app| {
    app.setting("ZipPreview").switch(true);
    let list = unfolded(app, &zip(&["b.txt", "a.exe", "src/main.rs", "../x.txt"]));
    assert_eq!(list, ["/", "a.exe", "(10 B)", "(10 B)"]);
    assert_eq!(app.page().buttons(), ["../", "src/", "b.txt"]);
    let card = app.unfolded();
    assert!(card.is_some());

    press(app);
    assert_eq!(app.unfolded(), None);
    press(app);
    assert_eq!(app.unfolded(), card);
    assert_eq!(texts(app), list);
    assert_eq!(app.fetched().len(), 1);

    app.setting("ZipPreview").switch(false);
    assert_eq!(app.unfolded(), None);
});

scenario!(folders_are_walked_by_the_path_line, |app| {
    app.setting("ZipPreview").switch(true);
    unfolded(app, &zip(&["a/b/c.txt", "a/d.txt"]));
    follow(app, "a/");
    assert_eq!(app.page().buttons(), ["/", "b/", "d.txt"]);
    assert_eq!(texts(app), ["a/", "(10 B)"]);
    follow(app, "b/");
    assert_eq!(app.page().buttons(), ["/", "a", "c.txt"]);
    assert_eq!(texts(app), ["b/", "(10 B)"]);
    follow(app, "a");
    assert_eq!(app.page().buttons(), ["/", "b/", "d.txt"]);
    follow(app, "/");
    assert_eq!(app.page().buttons(), ["a/"]);
});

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

scenario!(deflated_file_opens, |app| {
    app.setting("ZipPreview").switch(true);
    let file = |size| {
        pack(&[Packed {
            name: "hello.md",
            method: DEFLATED,
            bytes: HELLOS,
            size,
        }])
    };
    unfolded(app, &file(23));
    follow(app, "hello.md");
    assert_eq!(texts(app), ["hello hello hello hello"]);
    app.page().dismiss();
    assert_eq!(app.toasts(), Vec::<String>::new());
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

scenario!(long_list_is_drawn_in_parts, |app| {
    app.setting("ZipPreview").switch(true);
    let names = (0..250)
        .map(|at| format!("{at:03}.txt"))
        .collect::<Vec<_>>();
    let names = names.iter().map(String::as_str).collect::<Vec<_>>();
    let rows = |app: &App| {
        let page = app.page();
        page.buttons().iter().filter(|text| text.len() == 7).count()
    };
    unfolded(app, &zip(&names));
    assert_eq!(rows(app), 100);
    follow(app, "Show 100 more");
    assert_eq!(rows(app), 200);
    follow(app, "Show 100 more");
    assert_eq!(rows(app), 250);
    assert_eq!(app.page().buttons().len(), 250);
});

scenario!(bad_zip_is_named, |app| {
    app.setting("ZipPreview").switch(true);
    assert_eq!(unfolded(app, b"not a zip"), ["This is not a zip file"]);
    let whole = zip(&["a.txt"]);
    assert_eq!(unfolded(app, &whole[60..]), ["This zip is damaged"]);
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

scenario!(failed_download_is_named, |app| {
    app.setting("ZipPreview").switch(true);
    app.web_bytes(ZIP, 404, b"");
    press(app);
    assert_eq!(texts(app), ["This zip could not be downloaded"]);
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

scenario!(loaded_gifs_get_a_description, |app| {
    let loaded = |app: &App| {
        app.reads::<Vec<Received>>(Read::Messages { channel: 1 }, &[gifs(900)])
            .remove(0)
            .descriptions()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(loaded(app), ["", "my own words", "", ""]);
    app.setting("BetterGifAltText").switch(true);
    assert_eq!(loaded(app), DESCRIBED);
    app.setting("BetterGifAltText").switch(false);
    assert_eq!(loaded(app), ["", "my own words", "", ""]);
});

scenario!(zoom_setting_picks_its_switch, |app| {
    app.setting("UnlockedAvatarZoom").switch(true);
    assert_eq!(app.tweaks(), [Tweak::AvatarCropZoom(4)]);
    app.setting("zoomMultiplier").pick("5");
    assert_eq!(app.tweaks(), [Tweak::AvatarCropZoom(5)]);
    app.setting("zoomMultiplier").pick("16");
    assert_eq!(app.tweaks(), [Tweak::AvatarCropZoom(16)]);
    app.setting("UnlockedAvatarZoom").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(missing_crop_tool_keeps_the_rest, |app| {
    app.refuse("avatar-crop-zoom-4");
    app.setting("UnlockedAvatarZoom").switch(true);
    app.setting("ImageLink").switch(true);
    assert_eq!(app.tweaks(), [Tweak::KeepImageLinks]);
    assert!(app.stored().contains("the crop step was not found"));
});
