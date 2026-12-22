use std::time::{Duration, Instant};

use phoenix_runtime::Tweak;
use plugin_harness::{Api, App, Event, Message, Method, Read, scenario};
use serde_json::{Value, json};

const GUILD: u64 = 5_000;
const HERE: u64 = 6_000;
const THERE: u64 = 7_000;
const READABLE: &str = "66560";

fn key(guild: u64, id: u64) -> String {
    format!("{guild:020}:{id:020}")
}

fn server(app: &App, everyone: &str) {
    app.store(
        "guilds",
        &format!("{GUILD:020}"),
        &json!({
            "properties": { "owner_id": "99" },
            "roles": [{ "id": GUILD.to_string(), "permissions": everyone }],
        }),
    );
    app.store(
        "members",
        &key(GUILD, app.me()),
        &json!({ "user_id": app.me().to_string(), "roles": [] }),
    );
    for (id, name) in [(HERE, "here"), (THERE, "there")] {
        channel(app, id, name, &json!([]));
    }
}

fn channel(app: &App, id: u64, name: &str, overwrites: &Value) {
    app.store(
        "channels",
        &key(GUILD, id),
        &json!({
            "id": id.to_string(),
            "guild_id": GUILD.to_string(),
            "type": 0,
            "name": name,
            "nsfw": false,
            "permission_overwrites": overwrites,
        }),
    );
}

fn url(message: u64) -> String {
    format!("https://discord.com/channels/{GUILD}/{THERE}/{message}")
}

fn request(message: u64) -> Api {
    Api::Other {
        method: Method::Get,
        path: format!("/channels/{THERE}/messages?around={message}&limit=1"),
    }
}

fn original(message: u64) -> Value {
    json!({
        "id": message.to_string(),
        "channel_id": THERE.to_string(),
        "content": format!("original {message}"),
        "timestamp": "2026-12-22T10:00:00.000000+00:00",
        "author": { "id": "77", "username": "her", "global_name": "Her", "avatar": null },
        "attachments": [],
        "embeds": [],
    })
}

fn holding(id: u64, links: impl IntoIterator<Item = u64>) -> Message {
    let text = links.into_iter().map(url).collect::<Vec<_>>().join("\n");
    Message::new(id).in_channel(HERE).saying(&text)
}

struct ModuleClock {
    started: Instant,
    skipped: Duration,
}

impl ModuleClock {
    fn start() -> Self {
        Self {
            started: Instant::now(),
            skipped: Duration::ZERO,
        }
    }

    fn elapse(&mut self, app: &App, time: Duration) {
        app.elapse(time);
        self.skipped += time;
    }

    fn passed(&self) -> Duration {
        self.started.elapsed() + self.skipped
    }

    fn check_pace(&self, app: &App) {
        let sent = u64::try_from(app.requests().len()).unwrap();
        let most = 1 + (self.passed() + Duration::from_millis(1)).as_secs();
        assert!(sent <= most, "{sent} requests in {:?}", self.passed());
    }
}

fn second(app: &App) {
    app.elapse(Duration::from_secs(1));
}

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
});

scenario!(linked_message_becomes_a_preview, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));

    let first = app
        .receive(Event::MessageCreate, &holding(100, [1]))
        .unwrap();
    assert!(first.embeds().is_empty());
    second(app);

    let edited = app.edited().expect("the message gets its preview");
    let embed = &edited.embeds()[0];
    assert_eq!(edited.id(), Some(100));
    assert_eq!(edited.content(), "", "the text is never sent again");
    assert_eq!(embed["description"], "original 1");
    assert_eq!(embed["author"]["name"], "Her");
    assert_eq!(embed["footer"]["text"], "#there");
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(burst_of_links_is_fetched_one_at_a_time, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    for message in 1..=20 {
        app.answer(request(message), 200, &json!([original(message)]));
    }
    let mut clock = ModuleClock::start();
    for holder in 0..4 {
        let links = holder * 5 + 1..=holder * 5 + 5;
        app.gateway(Event::MessageCreate, &holding(100 + holder, links));
        clock.check_pace(app);
    }
    for _ in 0..60 {
        clock.elapse(app, Duration::from_millis(500));
        clock.check_pace(app);
    }
    let mut asked = app.requests();
    assert_eq!(asked.len(), 20);
    asked.dedup();
    assert_eq!(asked.len(), 20);
});

scenario!(unreadable_link_is_not_asked_again, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.reply(request(1), 403);
    app.reply(request(2), 404);
    app.answer(request(3), 200, &json!([original(4)]));
    for holder in 100..103 {
        app.gateway(Event::MessageCreate, &holding(holder, [1, 2, 3]));
        for _ in 0..5 {
            second(app);
        }
    }
    assert_eq!(app.requests().len(), 3);
    assert!(app.edited().is_none());
});

scenario!(rate_limit_pauses_fetching, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 429, &json!({ "retry_after": 5.0 }));
    app.answer(request(2), 200, &json!([original(2)]));
    let mut clock = ModuleClock::start();
    app.gateway(Event::MessageCreate, &holding(100, [1, 2]));
    let limited = app.requests();
    assert_eq!(limited[0], request(1));
    app.answer(request(1), 200, &json!([original(1)]));
    for _ in 0..8 {
        clock.elapse(app, Duration::from_millis(500));
        let held = app.requests().len() == 1;
        assert!(held || clock.passed() >= Duration::from_secs(5));
    }
    for _ in 0..5 {
        second(app);
    }
    assert_eq!(app.requests().len(), 3);
});

scenario!(endless_rate_limits_end_the_queue, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    for message in 1..=5 {
        app.answer(request(message), 429, &json!({ "retry_after": 1.0 }));
    }
    app.gateway(Event::MessageCreate, &holding(100, 1..=5));
    for _ in 0..30 {
        second(app);
    }
    assert_eq!(app.requests().len(), 4);
});

scenario!(cached_link_needs_no_request, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.cache(
        &Message::new(1)
            .in_channel(THERE)
            .saying("kept on this computer"),
    );
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    let again = app
        .receive(Event::MessageCreate, &holding(101, [1]))
        .unwrap();
    assert_eq!(again.embeds()[0]["description"], "kept on this computer");
    assert_eq!(app.requests(), []);
});

scenario!(previews_carry_no_outside_links, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    let mut message = original(1);
    message["content"] = json!("read https://example.com/a");
    message["embeds"] = json!([{
        "type": "image",
        "url": "https://example.com/a.png",
        "thumbnail": { "url": "https://example.com/a.png", "width": 4, "height": 3 },
    }]);
    app.answer(request(1), 200, &json!([message]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    let edited = app.edited().expect("the host takes the preview");
    assert_eq!(edited.embeds()[0]["description"], "read example.com/a");
    assert!(edited.embeds()[0].get("image").is_none());
});

scenario!(self_link_is_skipped, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    let own = Message::new(1).in_channel(THERE).saying(&url(1));
    app.gateway(Event::MessageCreate, &own);
    second(app);
    assert_eq!(app.requests(), []);
});

scenario!(unreadable_channel_is_never_asked, |app| {
    server(app, "0");
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    app.cache(&Message::new(2).in_channel(THERE).saying("secret"));
    app.gateway(Event::MessageCreate, &holding(100, [1, 2]));
    let unknown = Message::new(101)
        .in_channel(HERE)
        .saying("https://discord.com/channels/1/2/3 https://discord.com/channels/@me/2/3");
    app.gateway(Event::MessageCreate, &unknown);
    for _ in 0..5 {
        second(app);
    }
    assert_eq!(app.requests(), []);
    assert!(app.edited().is_none());
});

scenario!(hidden_channel_is_never_asked, |app| {
    server(app, READABLE);
    channel(
        app,
        THERE,
        "there",
        &json!([{ "id": GUILD.to_string(), "type": 0, "allow": "0", "deny": "1024" }]),
    );
    app.setting("MessageLinkEmbeds").switch(true);
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    assert_eq!(app.requests(), []);
});

scenario!(history_gets_previews_after_discord_has_it, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    let page = [
        holding(100, [1]),
        Message::new(99).in_channel(HERE).saying("hi"),
    ];
    let left: Vec<Value> = app.reads(Read::Messages { channel: HERE }, &page);
    assert!(left[0]["embeds"].as_array().unwrap().is_empty());
    for _ in 0..3 {
        second(app);
    }
    assert_eq!(
        app.edited().unwrap().embeds()[0]["description"],
        "original 1"
    );
});

scenario!(discords_own_embeds_stay, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    let message = || holding(100, [1]).video("https://youtu.be/abc", "A video");
    app.gateway(Event::MessageCreate, &message());
    second(app);
    assert!(app.edited().is_none(), "not in Discord's cache yet");
    app.cache(&message());
    for _ in 0..5 {
        second(app);
    }
    assert_eq!(app.edited().unwrap().titles(), ["A video", ""]);

    let update = app.receive(Event::MessageUpdate, &message()).unwrap();
    assert_eq!(update.titles(), ["A video", ""], "never twice");
});

scenario!(blacklisted_places_get_no_preview, |app| {
    server(app, READABLE);
    app.setting("idList").text(&THERE.to_string());
    app.setting("MessageLinkEmbeds").switch(true);
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    assert_eq!(app.requests(), []);

    app.setting("listMode").pick("whitelist");
    app.reply(request(1), 404);
    app.gateway(Event::MessageCreate, &holding(101, [1]));
    second(app);
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(turning_off_takes_previews_back, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    assert_eq!(app.edited().unwrap().embeds().len(), 1);

    app.setting("MessageLinkEmbeds").switch(false);
    assert_eq!(app.edited().unwrap().embeds().len(), 0);
});

scenario!(off_fetches_nothing, |app| {
    server(app, READABLE);
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    app.setting("MessageLinkEmbeds").switch(true);
    app.gateway(Event::MessageCreate, &holding(101, 1..=5));
    app.setting("MessageLinkEmbeds").switch(false);
    let asked = app.requests().len();
    for _ in 0..5 {
        second(app);
    }
    assert_eq!(app.requests().len(), asked);
});

scenario!(block_ads_holds_its_switch, |app| {
    app.setting("BetterYouTubeEmbeds").switch(true);
    assert_eq!(
        app.tweaks(),
        [Tweak::YoutubeBlockAds, Tweak::YoutubeUnblock]
    );

    app.setting("blockAds").switch(false);
    assert_eq!(app.tweaks(), [Tweak::YoutubeUnblock]);

    app.setting("fixBlockedEmbeds").switch(false);
    assert_eq!(app.tweaks(), []);

    app.setting("blockAds").switch(true);
    app.setting("BetterYouTubeEmbeds").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(volume_setting_picks_its_switch, |app| {
    app.setting("volume").number(33.0);
    assert_eq!(app.tweaks(), []);
    app.setting("FixSpotifyEmbeds").switch(true);
    assert_eq!(app.tweaks(), [Tweak::SpotifyEmbedVolume(35)]);

    app.setting("volume").number(250.0);
    assert_eq!(app.tweaks(), [Tweak::SpotifyEmbedVolume(100)]);

    app.setting("FixSpotifyEmbeds").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(volume_starts_at_ten, |app| {
    app.setting("FixSpotifyEmbeds").switch(true);
    assert_eq!(app.tweaks(), [Tweak::SpotifyEmbedVolume(10)]);
});

scenario!(missing_webview_hook_keeps_the_rest, |app| {
    for switch in [
        "youtube-block-ads",
        "youtube-unblock",
        "spotify-embed-volume-10",
    ] {
        app.refuse(switch);
    }
    server(app, READABLE);
    for toggle in [
        "BetterYouTubeEmbeds",
        "FixSpotifyEmbeds",
        "MessageLinkEmbeds",
    ] {
        app.setting(toggle).switch(true);
    }
    app.answer(request(1), 200, &json!([original(1)]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    assert_eq!(app.tweaks(), []);
    assert_eq!(app.requests(), [request(1)]);
    let stored = app.stored();
    assert!(stored.contains("so YouTube's stay as they are"));
    assert!(stored.contains("so Spotify's stay as they are"));
    assert!(!stored.contains("does not hand out messages"));
});
