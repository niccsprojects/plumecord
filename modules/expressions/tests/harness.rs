use phoenix_runtime::{Decoration, Tweak};
use plugin_harness::{App, Event, Message, Read, scenario};
use serde_json::{Value, json};

const MESSAGE: u64 = 7;

fn person(id: u64, avatar: Option<&str>) -> Value {
    json!({ "id": id.to_string(), "username": "someone", "avatar": avatar })
}

fn react(app: &App, event: &str, emoji: &Value, user: u64) {
    app.event(
        event,
        &json!({
            "channel_id": "1",
            "message_id": MESSAGE.to_string(),
            "user_id": user.to_string(),
            "emoji": emoji,
            "member": { "user": person(user, Some("face")) },
        }),
    );
}

fn shown(app: &App) -> Vec<String> {
    app.decorations(Decoration::MessageContent, MESSAGE)
        .iter()
        .flat_map(|drawn| &drawn.pieces)
        .map(|piece| match piece.icons.len() {
            0 => piece.text.clone(),
            count => {
                assert!(piece.icons.iter().all(|icon| icon.uri.is_some()));
                format!("{count} pictures")
            }
        })
        .collect()
}

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
    react(&app, "MESSAGE_REACTION_ADD", &json!({ "name": "joy" }), 3);
    assert!(shown(&app).is_empty());
});

scenario!(favorites_hold_their_switch, |app| {
    app.setting("FavoriteEmojiFirst").switch(true);
    assert_eq!(app.tweaks(), [Tweak::FavoriteEmojiFirst]);
    app.setting("FavoriteEmojiFirst").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(people_show_once_discord_loaded_them, |app| {
    app.setting("WhoReacted").switch(true);
    assert!(shown(&app).is_empty());

    let people = (10..17)
        .map(|id| person(id, Some("face")))
        .collect::<Vec<_>>();
    point(&app, "%F0%9F%91%8D", &people);
    assert_eq!(shown(&app), ["\u{1f44d}", "5 pictures", "+2"]);

    point(&app, "pog%3A55", &people[..1]);
    assert_eq!(
        shown(&app),
        ["\u{1f44d}", "5 pictures", "+2", "1 pictures", "1 pictures"]
    );
    assert!(app.requests().is_empty(), "no request of its own");
});

scenario!(people_come_and_go_live, |app| {
    app.setting("WhoReacted").switch(true);
    let joy = json!({ "id": null, "name": "joy" });
    react(&app, "MESSAGE_REACTION_ADD", &joy, 3);
    react(&app, "MESSAGE_REACTION_ADD", &joy, 4);
    assert_eq!(shown(&app), ["joy", "2 pictures"]);

    react(&app, "MESSAGE_REACTION_REMOVE", &joy, 3);
    assert_eq!(shown(&app), ["joy", "1 pictures"]);

    react(&app, "MESSAGE_REACTION_REMOVE_EMOJI", &joy, 0);
    assert!(shown(&app).is_empty());

    react(&app, "MESSAGE_REACTION_ADD", &joy, 3);
    react(&app, "MESSAGE_REACTION_REMOVE_ALL", &joy, 0);
    assert!(shown(&app).is_empty());

    react(&app, "MESSAGE_REACTION_ADD", &joy, 3);
    app.gateway(Event::MessageDelete, &Message::new(MESSAGE));
    assert!(shown(&app).is_empty());
    assert!(app.requests().is_empty(), "no request of its own");
});

scenario!(turning_off_forgets_everyone, |app| {
    app.setting("WhoReacted").switch(true);
    point(&app, "joy", &[person(3, None)]);
    assert_eq!(shown(&app), ["joy", "1 pictures"]);
    app.setting("WhoReacted").switch(false);
    app.setting("WhoReacted").switch(true);
    assert!(shown(&app).is_empty());
});
