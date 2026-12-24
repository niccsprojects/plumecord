use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(the_channel_is_kept_only_while_the_toggle_is_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting(TOGGLE).switch(true);
    assert_eq!(app.tweaks(), [Tweak::KeepChannel]);
    app.setting(TOGGLE).switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_missing_place_says_so, |app| {
    app.refuse("keep-channel");
    app.setting(TOGGLE).switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("The open channel was not found in this Discord version")
    );
});
