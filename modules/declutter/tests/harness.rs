use phoenix_runtime::Tweak;
use plugin_harness::scenario;

const TOGGLE: &str = "NoOnboardingDelay";

scenario!(the_wait_goes_only_while_the_toggle_is_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting(TOGGLE).switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoOnboardingDelay]);
    app.setting(TOGGLE).switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_missing_wait_says_so, |app| {
    app.refuse("no-onboarding-delay");
    app.setting(TOGGLE).switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("The wait was not found in this Discord version")
    );
});

const SETTINGS: &str = "BetterSettings";

scenario!(settings_fade_and_the_menu_stays_until_the_toggle_is_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting(SETTINGS).switch(true);
    assert_eq!(
        app.tweaks(),
        [Tweak::NoLayerFade, Tweak::OrganizeSettingsMenu]
    );
    app.setting("disableFade").switch(false);
    assert_eq!(app.tweaks(), [Tweak::OrganizeSettingsMenu]);
    app.setting("organizeMenu").switch(false);
    assert_eq!(app.tweaks(), []);
    app.setting("disableFade").switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoLayerFade]);
    app.setting("organizeMenu").switch(true);
    app.setting(SETTINGS).switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_missing_menu_says_so_and_the_fade_still_goes, |app| {
    app.refuse("organize-settings-menu");
    app.setting(SETTINGS).switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoLayerFade]);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("The gear's menu was not found in this Discord version")
    );
});

scenario!(a_missing_fade_says_so, |app| {
    app.refuse("no-layer-fade");
    app.setting(SETTINGS).switch(true);
    assert_eq!(app.tweaks(), [Tweak::OrganizeSettingsMenu]);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("The fade was not found in this Discord version")
    );
});
