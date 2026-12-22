use phoenix_runtime::{MenuTarget, Tweak};
use plugin_harness::{Message, scenario};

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
