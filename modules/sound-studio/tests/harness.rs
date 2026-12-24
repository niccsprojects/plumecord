use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(the_ringtone_is_secret_only_while_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("SecretRingToneEnabler").switch(true);
    assert_eq!(app.tweaks(), [Tweak::SecretRingtone]);
    app.restart();
    assert_eq!(app.tweaks(), [Tweak::SecretRingtone]);
    app.setting("SecretRingToneEnabler").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(only_snow_halation_swaps_the_choice, |app| {
    app.setting("onlySnow").switch(true);
    assert_eq!(app.tweaks(), []);
    app.setting("SecretRingToneEnabler").switch(true);
    assert_eq!(app.tweaks(), [Tweak::SecretRingtoneSnow]);
    app.setting("onlySnow").switch(false);
    assert_eq!(app.tweaks(), [Tweak::SecretRingtone]);
    app.setting("onlySnow").switch(true);
    assert_eq!(app.tweaks(), [Tweak::SecretRingtoneSnow]);
    app.setting("SecretRingToneEnabler").switch(false);
    assert_eq!(app.tweaks(), []);
});
