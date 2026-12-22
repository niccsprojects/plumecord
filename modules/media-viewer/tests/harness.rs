use phoenix_runtime::{MenuTarget, Tweak};
use plugin_harness::{App, Event, Message, Read, Received, scenario};

const TOGGLES: [&str; 5] = [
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
const PREVIEW: &str = "Preview";

fn zip(names: &[&str]) -> Vec<u8> {
    let mut list = Vec::new();
    for name in names {
        list.extend(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
        list.extend([5, 0, 0, 0, 10, 0, 0, 0]);
        list.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
        list.extend([0; 16]);
        list.extend(name.as_bytes());
    }
    let size = u32::try_from(list.len()).unwrap();
    let count = u16::try_from(names.len()).unwrap();
    list.extend(b"PK\x05\x06\0\0\0\0");
    list.extend(count.to_le_bytes());
    list.extend(count.to_le_bytes());
    list.extend(size.to_le_bytes());
    list.extend([0; 6]);
    list
}

scenario!(preview_button_sits_beside_zips_only, |app| {
    app.setting("ZipPreview").switch(true);
    let button = app.action_labeled(PREVIEW);
    assert!(button.is_beside_files());
    assert!(!app.has_menu_row(MenuTarget::Message, PREVIEW));

    let mixed = Message::new(7)
        .file("photo.png")
        .file("Pack.ZIP")
        .sized(25 << 20)
        .file("huge.zip")
        .sized((25 << 20) + 1);
    let shown = [0, 1, 2].map(|file| button.shown_beside(&mixed, file));
    assert_eq!(shown, [false, true, false]);

    app.setting("ZipPreview").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(missing_attachment_card_falls_back_to_the_menu, |app| {
    app.refuse("attachment-action-1");
    app.setting("ZipPreview").switch(true);
    app.setting("VoiceDownload").switch(true);

    let row = app.action_labeled(PREVIEW);
    assert!(!row.is_beside_files());
    assert!(app.has_menu_row(MenuTarget::Message, PREVIEW));
    assert!(row.shown_on(&Message::new(7).file("a.zip")));
    assert!(!row.shown_on(&Message::new(8).file("a.txt")));
    assert_eq!(app.tweaks(), [Tweak::VoiceDownload]);
});

scenario!(preview_lists_folders_first, |app| {
    app.setting("ZipPreview").switch(true);
    let texts = previewed(app, &zip(&["b.txt", "src/main.rs", "../x.exe"]));
    assert_eq!(
        texts,
        [
            "3 files, 30 B unpacked",
            "..",
            "x.exe",
            "10 B",
            "src",
            "main.rs",
            "10 B",
            "b.txt",
            "10 B",
        ]
    );
    assert_eq!(app.page().title(), "notes.zip");
    assert_eq!(app.fetched().len(), 1);
    assert_eq!(app.toasts(), Vec::<String>::new());
});

scenario!(long_list_is_drawn_in_parts, |app| {
    app.setting("ZipPreview").switch(true);
    let names = (0..250).map(|at| format!("{at:03}")).collect::<Vec<_>>();
    let names = names.iter().map(String::as_str).collect::<Vec<_>>();
    let rows = |app: &App| {
        let page = app.page();
        page.texts().iter().filter(|text| text.len() == 3).count()
    };
    previewed(app, &zip(&names));
    assert_eq!(rows(app), 100);
    app.page().press(0);
    assert_eq!(rows(app), 200);
    app.page().press(0);
    assert_eq!(rows(app), 250);
    assert_eq!(app.page().buttons(), Vec::<&str>::new());
});

scenario!(bad_zip_is_named, |app| {
    app.setting("ZipPreview").switch(true);
    assert_eq!(previewed(app, b"not a zip"), ["This is not a zip file"]);
    let whole = zip(&["a.txt"]);
    assert_eq!(previewed(app, &whole[30..]), ["This zip is damaged"]);
    assert!(app.running());
});

scenario!(zip_download_stops_at_the_cap, |app| {
    app.setting("ZipPreview").switch(true);
    let past = vec![0; (25 << 20) + 2];
    assert_eq!(previewed(app, &past), ["This zip is larger than 25 MB"]);
    assert_eq!(
        previewed(app, &past[1..]),
        ["This zip is larger than 25 MB"]
    );
    assert_eq!(previewed(app, &past[2..]), ["This is not a zip file"]);
    assert!(app.running());
});

scenario!(failed_download_is_named, |app| {
    app.setting("ZipPreview").switch(true);
    app.web_bytes(ZIP, 404, b"");
    app.action_labeled(PREVIEW)
        .press_beside(&Message::new(9).file("gone.zip"), 0);
    assert_eq!(app.page().texts(), ["This zip could not be downloaded"]);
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
