use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(the_plus_uploads_only_while_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("BetterUploadButton").switch(true);
    assert_eq!(app.tweaks(), [Tweak::UploadOnClick]);
    app.restart();
    assert_eq!(app.tweaks(), [Tweak::UploadOnClick]);
    app.setting("BetterUploadButton").switch(false);
    assert_eq!(app.tweaks(), []);
});
