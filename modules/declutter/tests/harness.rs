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
