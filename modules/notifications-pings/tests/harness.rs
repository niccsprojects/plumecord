use phoenix_runtime::Tweak;
use plugin_harness::scenario;

scenario!(counts_only_the_open_account_by_default, |app| {
    assert_eq!(app.tweaks(), [Tweak::OpenAccountBadge]);
});

scenario!(counts_every_account_once_switched_off, |app| {
    app.setting("OpenAccountBadge").switch(false);

    assert_eq!(app.tweaks(), []);
});

scenario!(keeps_running_where_the_badge_cannot_be_narrowed, |app| {
    app.refuse("open-account-badge");
    app.restart();

    assert!(app.running());
    assert_eq!(app.tweaks(), []);
});
