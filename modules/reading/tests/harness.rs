use phoenix_runtime::Tweak;
use plugin_harness::scenario;

const TOGGLES: [&str; 3] = [
    "ShikiCodeblocks",
    "DontRoundMyTimestamps",
    "FixCodeblockGap",
];

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("codeTheme").pick("nord");
    assert_eq!(app.tweaks(), []);
});

scenario!(each_toggle_holds_its_switch_and_lets_go, |app| {
    for toggle in TOGGLES {
        app.setting(toggle).switch(true);
    }
    let held = app.tweaks();
    for switch in [
        Tweak::CodeTheme(0),
        Tweak::WholeRelativeTimes,
        Tweak::NoCodeBlockGap,
    ] {
        assert!(held.contains(&switch), "{switch:?}");
    }
    for toggle in TOGGLES {
        app.setting(toggle).switch(false);
    }
    assert_eq!(app.tweaks(), []);
});

scenario!(code_follows_the_picked_theme, |app| {
    app.setting("ShikiCodeblocks").switch(true);
    assert_eq!(app.tweaks(), [Tweak::CodeTheme(0)]);
    for (theme, number) in [("github", 1), ("nord", 5), ("catppuccin", 7)] {
        app.setting("codeTheme").pick(theme);
        assert_eq!(app.tweaks(), [Tweak::CodeTheme(number)], "{theme}");
    }
});

scenario!(a_missing_place_leaves_the_others_on, |app| {
    app.refuse("whole-relative-times");
    for toggle in TOGGLES {
        app.setting(toggle).switch(true);
    }
    assert_eq!(app.tweaks().len(), 2);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("relative times were not found in this Discord build")
    );
});
