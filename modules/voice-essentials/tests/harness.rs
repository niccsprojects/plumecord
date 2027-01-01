use phoenix_runtime::Tweak;
use plugin_harness::scenario;

const TOGGLE: &str = "VcNarrator";

scenario!(the_voice_is_there_only_while_the_toggle_is_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting(TOGGLE).switch(true);
    assert_eq!(app.tweaks(), [Tweak::Narrator]);
    app.setting(TOGGLE).switch(false);
    assert_eq!(app.tweaks(), []);
});
