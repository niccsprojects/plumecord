use phoenix_runtime::{CodeLook, Tweak};
use plugin_harness::scenario;

const TOGGLES: [&str; 3] = [
    "ShikiCodeblocks",
    "DontRoundMyTimestamps",
    "FixCodeblockGap",
];

const fn look(theme: u8, opacity: u8, icons: u8) -> Tweak {
    Tweak::CodeTheme(CodeLook {
        theme,
        opacity,
        icons,
    })
}

scenario!(each_toggle_holds_its_switch_and_lets_go, |app| {
    for toggle in TOGGLES {
        app.setting(toggle).switch(true);
    }
    let held = app.tweaks();
    for switch in [
        look(0, 100, 1),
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
