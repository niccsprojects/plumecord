use std::time::{Duration, Instant};

use phoenix_runtime::{Decoration, Tweak};
use plugin_harness::{Api, App, Change, Message, Method, scenario};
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

scenario!(endless_rate_limits_end_in_a_long_pause, |app| {
    app.setting("WhoReacted").switch(true);
    app.cache(&Message::new(MESSAGE).reacted(reaction(THUMB, 3, 0)));
    let request = reactors(MESSAGE, THUMB_PATH, 0);
    app.answer(request, 429, &json!({ "retry_after": 1.0 }));
    stay(&app, &[MESSAGE], Duration::from_secs(30));
    assert_eq!(app.requests().len(), 3);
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
