use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(turning_the_toggle_on_takes_the_tweak, |app| {
    assert_eq!(app.tweaks(), []);

    app.setting("Example").switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoF1]);

    app.setting("Example").switch(false);
    assert_eq!(app.tweaks(), []);
});
