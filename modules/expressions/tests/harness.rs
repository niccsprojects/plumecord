use std::time::{Duration, Instant};

use phoenix_runtime::{Decoration, Tweak};
use plugin_harness::{Api, App, Change, Event, Message, Method, Read, scenario};
use serde_json::{Value, json};

const MESSAGE: u64 = 7;
const THUMB: &str = "\u{1f44d}";
const THUMB_PATH: &str = "%F0%9F%91%8D";
const STEP: Duration = Duration::from_millis(200);

scenario!(stickers_wait_only_while_the_toggle_is_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("StickerPaste").switch(true);
    assert_eq!(app.tweaks(), [Tweak::StickerPaste]);
    assert!(app.requests().is_empty());
    app.setting("StickerPaste").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_missed_sticker_place_keeps_the_toggle_off, |app| {
    app.refuse("sticker-paste");
    app.setting("StickerPaste").switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("the place where a sticker is picked was not found")
    );
});

fn person(id: u64, avatar: Option<&str>) -> Value {
    json!({ "id": id.to_string(), "username": "someone", "avatar": avatar })
}

fn people(count: u64) -> Vec<Value> {
    (10..10 + count.min(10))
        .map(|id| person(id, Some("face")))
        .collect()
}

fn reactors(message: u64, emoji: &str, burst: u8) -> Api {
    Api::Other {
        method: Method::Get,
        path: format!("/channels/1/messages/{message}/reactions/{emoji}?limit=10&type={burst}"),
    }
}

fn reaction(name: &str, normal: u64, burst: u64) -> Value {
    json!({
        "emoji": { "id": null, "name": name },
        "count": normal + burst,
        "count_details": { "burst": burst, "normal": normal },
    })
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

fn shown_on(app: &App, message: u64) -> Vec<(String, usize)> {
    app.decorations(Decoration::ReactionPill, message)
        .iter()
        .flat_map(|drawn| &drawn.pieces)
        .map(|piece| {
            assert!(piece.icons.iter().all(|icon| icon.uri.is_some()));
            let mut lines = piece.text.lines();
            let reaction = lines.next().unwrap().to_owned();
            assert_eq!(lines.count(), piece.icons.len());
            (reaction, piece.icons.len())
        })
        .collect()
}

fn shown(app: &App) -> Vec<(String, usize)> {
    shown_on(app, MESSAGE)
}

fn faces(emoji: &str, count: usize) -> (String, usize) {
    (emoji.to_owned(), count)
}

fn stay(app: &App, on_screen: &[u64], time: Duration) {
    let mut left = time;
    while !left.is_zero() {
        for &message in on_screen {
            let _ = shown_on(app, message);
        }
        app.elapse(STEP);
        left = left.saturating_sub(STEP);
    }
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

scenario!(the_gif_picker_holds_its_switch, |app| {
    app.setting("BetterGifPicker").switch(true);
    assert_eq!(app.tweaks(), [Tweak::GifFavoritesFirst]);
    app.setting("BetterGifPicker").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(each_reaction_on_screen_is_asked_for_once, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(
        &Message::new(MESSAGE)
            .reacted(reaction(THUMB, 200, 1))
            .reacted(json!({
                "emoji": { "id": "55", "name": "pog" },
                "count": 5,
                "count_details": { "burst": 0, "normal": 5 },
            })),
    );
    app.answer(reactors(MESSAGE, THUMB_PATH, 0), 200, &people(200));
    app.answer(reactors(MESSAGE, THUMB_PATH, 1), 200, &people(1));
    app.answer(reactors(MESSAGE, "pog%3A55", 0), 200, &people(5));
    stay(&app, &[MESSAGE], Duration::from_secs(6));
    assert_eq!(
        shown(&app),
        [faces(THUMB, 5), faces("+\u{1f44d}", 1), faces("55", 5)]
    );
    assert_eq!(
        app.requests(),
        [
            reactors(MESSAGE, THUMB_PATH, 0),
            reactors(MESSAGE, THUMB_PATH, 1),
            reactors(MESSAGE, "pog%3A55", 0),
        ]
    );
});

scenario!(nothing_is_asked_for_what_left_the_screen, |app| {
    app.setting("WhoReacted").switch(true);
    let ids = (1..=20).collect::<Vec<_>>();
    for &id in &ids {
        app.cache(&Message::new(id).reacted(reaction(THUMB, 3, 0)));
        app.answer(reactors(id, THUMB_PATH, 0), 200, &people(3));
    }
    let asked = |ids: &[u64]| {
        let expected = ids
            .iter()
            .map(|id| reactors(*id, THUMB_PATH, 0))
            .collect::<Vec<_>>();
        assert_eq!(app.requests(), expected);
    };
    stay(&app, &ids, Duration::from_millis(600));
    asked(&[20]);
    stay(&app, &[4, 5], Duration::from_secs(5));
    asked(&[20, 5, 4]);
    stay(&app, &[], Duration::from_secs(5));
    asked(&[20, 5, 4]);
    stay(&app, &[6], Duration::from_secs(3));
    asked(&[20, 5, 4, 6]);
});

scenario!(requests_are_a_second_apart, |app| {
    app.setting("WhoReacted").switch(true);
    let ids = (1..=8).collect::<Vec<_>>();
    for &id in &ids {
        app.cache(&Message::new(id).reacted(reaction(THUMB, 3, 0)));
        app.answer(reactors(id, THUMB_PATH, 0), 200, &people(3));
    }
    let started = Instant::now();
    for step in 1..=60_u32 {
        stay(&app, &ids, STEP);
        let passed = started.elapsed() + STEP * step + Duration::from_millis(1);
        let most = usize::try_from(passed.as_secs()).unwrap() + 1;
        assert!(app.requests().len() <= most, "{:?}", app.requests());
    }
    assert_eq!(app.requests().len(), 8);
});

scenario!(discord_can_ask_to_wait, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    let request = reactors(MESSAGE, THUMB_PATH, 0);
    app.answer(request.clone(), 429, &json!({ "retry_after": 5.0 }));
    stay(&app, &[MESSAGE], Duration::from_secs(1));
    assert_eq!(app.requests().len(), 1);
    app.answer(request.clone(), 200, &people(3));
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(app.requests().len(), 1);
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(app.requests().len(), 2);
    assert_eq!(shown(&app), [faces(THUMB, 3)]);
});

scenario!(endless_rate_limits_end_in_a_long_pause, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    let request = reactors(MESSAGE, THUMB_PATH, 0);
    app.answer(request, 429, &json!({ "retry_after": 1.0 }));
    stay(&app, &[MESSAGE], Duration::from_secs(30));
    assert_eq!(app.requests().len(), 3);
});

scenario!(a_refused_reaction_is_not_asked_again, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    app.reply(reactors(MESSAGE, THUMB_PATH, 0), 403);
    stay(&app, &[MESSAGE], Duration::from_secs(8));
    assert_eq!(app.requests().len(), 1);
    assert!(shown(&app).is_empty());
});

scenario!(a_face_names_its_person_while_it_opens_profiles, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 2, 0)));
    app.answer(
        reactors(MESSAGE, THUMB_PATH, 0),
        200,
        &[person(10, Some("face")), person(11, None)],
    );
    stay(&app, &[MESSAGE], Duration::from_secs(2));
    let text = || {
        let drawn = app.decorations(Decoration::ReactionPill, MESSAGE);
        drawn[0].pieces[0].text.clone()
    };
    assert_eq!(text(), format!("{THUMB}\n10\n11"));
    app.setting("clickableAvatars").switch(false);
    assert_eq!(text(), THUMB);
});

scenario!(many_different_reactions_stay_plain, |app| {
    app.setting("WhoReacted").switch(true);
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    let message = names.iter().fold(Message::new(MESSAGE), |message, name| {
        message.reacted(reaction(name, 2, 0))
    });
    app.cache(&message);
    stay(&app, &[MESSAGE], Duration::from_secs(4));
    assert!(app.requests().is_empty());
    assert!(shown(&app).is_empty());
});

scenario!(limits_follow_the_settings, |app| {
    app.setting("WhoReacted").switch(true);
    app.setting("reactionLimit").number(1.0);
    let message = Message::new(MESSAGE)
        .reacted(reaction("a", 2, 0))
        .reacted(reaction("b", 3, 0));
    app.cache(&message);
    for name in ["a", "b"] {
        app.answer(reactors(MESSAGE, name, 0), 200, &people(3));
    }
    stay(&app, &[MESSAGE], Duration::from_secs(4));
    assert!(app.requests().is_empty());

    app.setting("reactionLimit").number(2.0);
    app.setting("reactorLimit").number(2.0);
    stay(&app, &[MESSAGE], Duration::from_secs(4));
    assert_eq!(app.requests(), [reactors(MESSAGE, "a", 0)]);
    let on = shown(&app);
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].0, "a");
});

scenario!(people_come_and_go_live, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE));
    assert!(shown(&app).is_empty());
    let joy = json!({ "id": null, "name": "joy" });
    react(&app, "MESSAGE_REACTION_ADD", &joy, 3);
    react(&app, "MESSAGE_REACTION_ADD", &joy, 4);
    assert_eq!(app.redrawn(MESSAGE), 2);
    assert_eq!(shown(&app), [faces("joy", 2)]);

    react(&app, "MESSAGE_REACTION_REMOVE", &joy, 3);
    assert_eq!(shown(&app), [faces("joy", 1)]);

    react(&app, "MESSAGE_REACTION_REMOVE_EMOJI", &joy, 0);
    assert!(shown(&app).is_empty());

    react(&app, "MESSAGE_REACTION_ADD", &joy, 3);
    react(&app, "MESSAGE_REACTION_REMOVE_ALL", &joy, 0);
    assert!(shown(&app).is_empty());

    react(&app, "MESSAGE_REACTION_ADD", &joy, 3);
    assert_eq!(shown(&app), [faces("joy", 1)]);
    app.gateway(Event::MessageDelete, &Message::new(MESSAGE));
    assert!(shown(&app).is_empty());
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert!(app.requests().is_empty(), "everybody was known");
});

scenario!(somebody_unknown_comes_from_the_cache, |app| {
    app.setting("WhoReacted").switch(true);
    app.store("users", &format!("{:020}", 88), &person(88, Some("cached")));
    app.cache(&Message::new(MESSAGE));
    assert!(shown(&app).is_empty());
    app.event(
        "MESSAGE_REACTION_ADD",
        &json!({
            "channel_id": "1",
            "message_id": MESSAGE.to_string(),
            "user_id": "88",
            "emoji": { "id": null, "name": "joy" },
        }),
    );
    assert_eq!(shown(&app), [faces("joy", 1)]);
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert!(app.requests().is_empty());
});

scenario!(what_discord_loads_itself_is_not_asked_again, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    let _ = shown(&app);
    let answer = people(3);
    let left: Value = app.reads(
        Read::Reactors {
            channel: 1,
            message: MESSAGE,
            emoji: THUMB_PATH,
        },
        &answer,
    );
    assert_eq!(left, json!(answer), "Discord's answer stays as it was");
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(shown(&app), [faces(THUMB, 3)]);
    assert!(app.requests().is_empty());
});

scenario!(turning_off_forgets_everyone_and_asks_nothing, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    app.answer(reactors(MESSAGE, THUMB_PATH, 0), 200, &people(3));
    let _ = shown(&app);
    app.setting("WhoReacted").switch(false);
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert!(app.requests().is_empty());
    app.setting("WhoReacted").switch(true);
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(shown(&app), [faces(THUMB, 3)]);
});

scenario!(people_i_blocked_or_ignore_are_left_out, |app| {
    app.store(
        "relationships",
        &format!("{:020}", 11),
        &json!({ "id": "11", "user_id": "11", "type": 2 }),
    );
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    app.answer(reactors(MESSAGE, THUMB_PATH, 0), 200, &people(3));
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(shown(&app), [faces(THUMB, 2)]);
    assert_eq!(app.requests().len(), 1);

    app.change(Change::Ignored { user: 12 });
    assert_eq!(shown(&app), [faces(THUMB, 1)]);
    app.change(Change::Forgiven { user: 11 });
    assert_eq!(shown(&app), [faces(THUMB, 2)]);
});

fn channel_where_i_may(app: &App, everyone: u64) {
    app.store(
        "guilds",
        &format!("{:020}", 5_000),
        &json!({
            "properties": { "owner_id": "99", "name": "Home" },
            "roles": { "5000": { "id": "5000", "permissions": everyone.to_string() } },
        }),
    );
    app.store(
        "members",
        &format!("{:020}:{:020}", 5_000, app.me()),
        &json!({ "user_id": app.me().to_string(), "roles": [] }),
    );
    app.store(
        "channels",
        &format!("{:020}:{:020}", 5_000, 1),
        &json!({ "id": "1", "guild_id": "5000", "type": 0, "name": "news" }),
    );
}

const SEE: u64 = 1 << 10;
const WRITE: u64 = 1 << 11;

scenario!(channels_i_can_only_read_stay_plain_when_set_to, |app| {
    channel_where_i_may(app, SEE);
    app.setting("WhoReacted").switch(true);
    app.setting("disableReadOnlyChannels").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    app.answer(reactors(MESSAGE, THUMB_PATH, 0), 200, &people(3));
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert!(app.requests().is_empty());
    assert!(shown(&app).is_empty());

    app.setting("disableReadOnlyChannels").switch(false);
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(shown(&app), [faces(THUMB, 3)]);
});

scenario!(channels_i_can_write_in_show_avatars_all_the_same, |app| {
    channel_where_i_may(app, SEE | WRITE);
    app.setting("WhoReacted").switch(true);
    app.setting("disableReadOnlyChannels").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    app.answer(reactors(MESSAGE, THUMB_PATH, 0), 200, &people(3));
    stay(&app, &[MESSAGE], Duration::from_secs(3));
    assert_eq!(shown(&app), [faces(THUMB, 3)]);
});
