use phoenix_runtime::{Decoration, MenuTarget};
use plugin_harness::{Api, App, Event, Message, Method, scenario};
use serde_json::json;

fn line(app: &App, message: u64) -> Option<String> {
    let drawn = app.decorations(Decoration::MessageContent, message);
    Some(drawn.first()?.pieces.first()?.text.clone())
}

scenario!(a_long_message_gets_a_line, |app| {
    app.setting("GuideSamples").switch(true);
    app.setting("leastWords").number(3.0);
    app.gateway(
        Event::MessageCreate,
        &Message::new(7).saying("one two three"),
    );
    assert_eq!(line(app, 7).as_deref(), Some("3 words"));
});

scenario!(the_line_follows_its_settings, |app| {
    app.setting("GuideSamples").switch(true);
    app.setting("leastWords").number(3.0);
    app.gateway(
        Event::MessageCreate,
        &Message::new(7).saying("one two three"),
    );
    app.gateway(Event::MessageCreate, &Message::new(8).saying("one"));
    assert_eq!(line(app, 8), None);

    app.setting("lineStyle").pick("minutes");
    app.setting("linePrefix").text("about ");
    app.setting("lineDots").switch(true);
    assert_eq!(line(app, 7).as_deref(), Some("· about 1 min ·"));
});

scenario!(an_older_message_is_looked_up, |app| {
    app.cache(&Message::new(9).saying("one two three"));
    app.setting("GuideSamples").switch(true);
    app.setting("leastWords").number(3.0);
    assert_eq!(line(app, 9).as_deref(), Some("3 words"));
});

scenario!(a_link_is_copied_as_markdown, |app| {
    app.setting("GuideSamples").switch(true);
    app.action_labeled("Copy Link as Markdown")
        .press(&Message::new(5).in_channel(4));
    assert_eq!(
        app.copied(),
        ["[message](https://discord.com/channels/@me/4/5)"]
    );
});

scenario!(a_name_is_copied_and_counted, |app| {
    let user = app.user();
    let _ = app.dm_with(user);
    app.setting("GuideSamples").switch(true);
    let id = user.id();
    app.menu_row(MenuTarget::User, "Copy Username").press(id);
    assert_eq!(app.copied(), [user.username()]);
    assert!(app.stored().contains("copied"));

    app.pick(0);
    app.setting("clearCounts").press();
    assert!(!app.stored().contains("copied"));
});

scenario!(pins_are_counted, |app| {
    let pins = Api::Other {
        method: Method::Get,
        path: "/channels/4/messages/pins".to_owned(),
    };
    app.setting("GuideSamples").switch(true);
    let row = app.menu_row(MenuTarget::Channel, "Count Pins");
    app.answer(pins.clone(), 200, &json!({ "items": [{}, {}] }));
    row.press(4);
    app.reply(pins, 403);
    row.press(4);
    assert_eq!(app.toasts(), ["2 pins", "Couldn't load the pins"]);
});
