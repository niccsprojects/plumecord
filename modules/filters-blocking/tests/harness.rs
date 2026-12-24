use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(likely_spammers_show_only_while_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("iLoveSpam").switch(true);
    assert_eq!(app.tweaks(), [Tweak::ShowSpam]);
    app.restart();
    assert_eq!(app.tweaks(), [Tweak::ShowSpam]);
    app.setting("iLoveSpam").switch(false);
    assert_eq!(app.tweaks(), []);
});
