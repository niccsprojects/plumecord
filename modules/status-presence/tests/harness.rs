use plugin_harness::scenario;

const STATUS: &str = "Status Presets";

scenario!(a_status_is_only_sent_with_a_click, |app| {
    app.setting("StatusPresets").switch(true);
    let rows = app.status_actions();
    let row = rows
        .iter()
        .find(|row| row.label() == STATUS)
        .expect("the row is in the status menu");
    assert!(app.raw_requests().is_empty());
    row.press(app.user());
    assert!(app.raw_requests().is_empty());
    app.setting("StatusPresets").switch(false);
    assert!(app.status_actions().is_empty());
    assert!(app.raw_requests().is_empty());
});
