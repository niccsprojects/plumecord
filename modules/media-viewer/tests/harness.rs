use plugin_harness::scenario;

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
});
