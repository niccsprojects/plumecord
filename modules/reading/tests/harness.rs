use phoenix_runtime::moment::{Formats, kept};
use phoenix_runtime::{CodeLook, Tweak};
use plugin_harness::{App, scenario};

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

scenario!(code_follows_its_settings, |app| {
    app.setting("ShikiCodeblocks").switch(true);
    assert_eq!(app.tweaks(), [look(0, 100, 1)]);
    for (theme, number) in [("andromeeda", 1), ("vitesse-light", 59), ("dark-plus", 0)] {
        app.setting("codeTheme").pick(theme);
        assert_eq!(app.tweaks(), [look(number, 100, 1)], "{theme}");
    }
    app.setting("codeIcons").pick("colored");
    app.setting("codeOpacity").number(40.4);
    assert_eq!(app.tweaks(), [look(0, 40, 2)]);
    app.setting("codeOpacity").number(900.0);
    app.setting("codeIcons").pick("none");
    assert_eq!(app.tweaks(), [look(0, 100, 0)]);
});

const TIMES: [&str; 8] = [
    "[calendar]",
    "LT",
    "LLLL • [relative]",
    "[calendar]",
    "[Today at] HH:mm:ss",
    "[Yesterday at] HH:mm:ss",
    "ddd DD.MM.YYYY HH:mm:ss",
    "ddd DD.MM.YYYY HH:mm:ss",
];

fn formats(app: &App) -> Formats {
    let held = app.tweaks();
    let [Tweak::MessageTimes(id)] = held.as_slice() else {
        panic!("one set of formats is held, not {held:?}");
    };
    (*kept(*id).unwrap()).clone()
}

scenario!(times_start_with_the_formats_of_the_original, |app| {
    app.setting("CustomTimestamps").switch(true);
    assert_eq!(Some(formats(app)), Formats::read(&TIMES.join("\n")));
    app.setting("CustomTimestamps").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(times_follow_what_is_typed, |app| {
    app.setting("CustomTimestamps").switch(true);
    app.setting("compactFormat").text("HH:mm:ss");
    app.setting("cozyFormat").text("");
    let mut wanted = TIMES;
    wanted[0] = "";
    wanted[1] = "HH:mm:ss";
    assert_eq!(Some(formats(app)), Formats::read(&wanted.join("\n")));
    app.setting("tooltipFormat").text("YYYY\nMM");
    wanted[2] = "YYYY MM";
    assert_eq!(Some(formats(app)), Formats::read(&wanted.join("\n")));
    assert!(app.running());
});

scenario!(times_that_were_not_found_say_so, |app| {
    app.refuse(&format!("message-times-{}", TIMES.join("\n")));
    app.setting("CustomTimestamps").switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("the times of messages were not found in this Discord version")
    );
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
            .contains("relative times were not found in this Discord version")
    );
});
