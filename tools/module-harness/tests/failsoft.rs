mod failsoft {
    use phoenix_runtime::Tweak;
    use plugin_harness::scenario;

    scenario!(missing_hook_turns_off_one_toggle_only, |app| {
        app.setting("Good").switch(true);
        app.setting("Missing").switch(true);
        assert_eq!(app.tweaks(), [Tweak::NoF1]);

        app.setting("Good").switch(false);
        assert_eq!(app.tweaks(), []);

        app.setting("Good").switch(true);
        assert_eq!(app.tweaks(), [Tweak::NoF1]);
    });
}
