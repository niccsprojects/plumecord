use phoenix_runtime::{LyricsLook, MusicLook, Tweak};
use plugin_harness::scenario;

const LOOK: MusicLook = MusicLook {
    browsers: true,
    hover_buttons: false,
    hides: true,
};

scenario!(the_panel_is_held_only_while_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("MusicPanel").switch(true);
    assert_eq!(app.tweaks(), [Tweak::Music(LOOK)]);
    app.setting("browsers").switch(false);
    let without = MusicLook {
        browsers: false,
        ..LOOK
    };
    assert_eq!(app.tweaks(), [Tweak::Music(without)]);
    app.setting("Lyrics").switch(true);
    let plain = LyricsLook {
        in_row: false,
        above: false,
    };
    assert_eq!(app.tweaks(), [Tweak::Lyrics(plain), Tweak::Music(without)]);
    app.setting("Lyrics").switch(false);
    app.setting("MusicPanel").switch(false);
    assert_eq!(app.tweaks(), []);
});
