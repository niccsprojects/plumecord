use std::time::{Duration, Instant};

use phoenix_runtime::links::Link;
use phoenix_runtime::{Decoration, MenuTarget, Tweak};
use plugin_harness::{Api, App, Change, Event, Message, Method, Read, scenario};
use serde_json::{Value, json};

const GUILD: u64 = 5_000;
const HERE: u64 = 6_000;
const THERE: u64 = 7_000;
const READABLE: &str = "66560";
const ROWS: &str = "message-embed";

fn key(guild: u64, id: u64) -> String {
    format!("{guild:020}:{id:020}")
}

fn server(app: &App, everyone: &str) {
    app.store(
        "guilds",
        &format!("{GUILD:020}"),
        &json!({
            "properties": { "owner_id": "99", "icon": "abc123", "name": "Home" },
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

scenario!(linked_message_becomes_a_preview, |app| {
    server(app, READABLE);
    app.refuse(ROWS);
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
    assert_eq!(embed["description"], "**Her**\noriginal 1");
    assert_eq!(embed["author"]["name"], "Home - #there");
    assert_eq!(
        embed["author"]["icon_url"],
        format!("https://cdn.discordapp.com/icons/{GUILD}/abc123.png?size=64")
    );
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(previews_stay_with_the_account_in_front, |app| {
    server(app, READABLE);
    app.refuse(ROWS);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));

    app.behind(|| app.gateway(Event::MessageCreate, &holding(100, [1])));
    second(app);
    assert_eq!(app.requests(), [], "nobody asks for the other account");

    app.events_of(0);
    app.gateway(Event::MessageCreate, &holding(101, [1]));
    second(app);
    assert_eq!(app.requests(), [request(1)]);
    app.events_of(1);
    assert!(app.edited().is_none(), "the other account may not read it");
    app.events_of(0);
    assert_eq!(app.edited().expect("the preview").id(), Some(101));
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

scenario!(links_of_a_message_load_in_order, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 429, &json!({ "retry_after": 5.0 }));
    app.gateway(Event::MessageCreate, &holding(100, [1, 2]));
    let limited = app.requests();
    assert_eq!(limited[0], request(1));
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
    app.refuse(ROWS);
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
    let text = again.embeds()[0]["description"].as_str().unwrap();
    assert!(text.ends_with("\nkept on this computer"), "{text}");
    assert_eq!(app.requests(), []);
});

scenario!(previews_carry_no_outside_links, |app| {
    server(app, READABLE);
    app.refuse(ROWS);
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
    assert_eq!(
        edited.embeds()[0]["description"],
        "**Her**\nread example.com/a"
    );
    assert!(edited.embeds()[0].get("image").is_none());
});

scenario!(a_preview_shows_every_picture_and_the_embeds, |app| {
    server(app, READABLE);
    app.refuse(ROWS);
    app.setting("MessageLinkEmbeds").switch(true);
    let file = |name: &str, kind: &str| {
        json!({
            "id": "1", "filename": name, "content_type": kind, "width": 4, "height": 3,
            "url": format!("https://cdn.discordapp.com/{name}"),
            "proxy_url": format!("https://media.discordapp.net/{name}"),
        })
    };
    let mut message = original(1);
    message["author"]["global_name"] = json!("*Her*");
    message["attachments"] = json!([
        file("a.png", "image/png"),
        file("b.png", "image/png"),
        file("SPOILER_c.png", "image/png"),
    ]);
    message["embeds"] = json!([{
        "type": "rich",
        "title": "News",
        "description": "at https://example.com/a",
        "image": {
            "url": "https://example.com/d.png",
            "proxy_url": "https://images-ext-1.discordapp.net/d.png",
        },
    }]);
    app.answer(request(1), 200, &json!([message]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    let edited = app.edited().expect("the host takes the preview");
    let embeds = edited.embeds();
    let pictures = embeds
        .iter()
        .map(|embed| embed["image"]["proxy_url"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        pictures,
        [
            "https://media.discordapp.net/a.png",
            "https://media.discordapp.net/b.png",
            "https://images-ext-1.discordapp.net/d.png",
        ]
    );
    assert!(embeds.iter().all(|embed| embed["url"] == url(1)));
    assert_eq!(
        embeds[0]["description"],
        "**\\*Her\\***\noriginal 1\n**News**\nat example.com/a\n1 file"
    );
});

scenario!(discord_draws_the_linked_message_itself, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    let mut message = original(1);
    message["content"] = json!("read https://example.com/a");
    message["embeds"] = json!([
        { "type": "rich", "url": url(2), "author": { "name": "Home - #there" } },
        { "type": "rich", "title": "News" },
    ]);
    app.answer(request(1), 200, &json!([message]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);

    let edited = app.edited().expect("the host takes the preview");
    assert_eq!(
        edited.embeds(),
        [json!({
            "type": "rich",
            "url": url(1),
            "author": {
                "name": "Home - #there",
                "url": url(1),
                "icon_url": format!("https://cdn.discordapp.com/icons/{GUILD}/abc123.png?size=64"),
                "proxy_icon_url":
                    format!("https://cdn.discordapp.com/icons/{GUILD}/abc123.png?size=64"),
            },
        })]
    );
    let row = tooltip(app, Decoration::MessageEmbed, 1).expect("the engine gets the message");
    let row = serde_json::from_str::<Value>(&row).unwrap();
    assert_eq!(row["content"], "read https://example.com/a");
    assert_eq!(row["author"], message["author"]);
    assert_eq!(
        row["embeds"],
        json!([{ "type": "rich", "title": "News" }]),
        "no preview in a preview"
    );
    assert_eq!(tooltip(app, Decoration::MessageEmbed, 2), None);

    let short = |choice: &str, message: u64, embeds: &Value| {
        app.setting("automodEmbeds").pick(choice);
        let mut linked = original(message);
        linked["embeds"] = embeds.clone();
        app.answer(request(message), 200, &json!([linked]));
        app.gateway(Event::MessageCreate, &holding(100 + message, [message]));
        second(app);
        let edited = app.edited().expect("the host takes the preview");
        edited.embeds()[0].get("description").is_some()
    };
    let (none, some) = (json!([]), json!([{ "type": "rich", "title": "News" }]));
    assert!(!short("never", 3, &none));
    assert!(short("always", 4, &some));
    assert!(short("prefer", 5, &none), "text fits the short form");
    assert!(!short("prefer", 6, &some), "embeds need the whole message");
});

scenario!(a_tooltip_says_that_it_loads, |app| {
    server(app, READABLE);
    app.setting("MessageLinkTooltip").switch(true);
    app.answer(request(1), 429, &json!({ "retry_after": 2.0 }));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    point(app, 1);
    assert_eq!(
        tooltip(app, Decoration::LinkTooltip, 1).as_deref(),
        Some("Loading...")
    );
});

scenario!(a_direct_message_names_the_other_person, |app| {
    app.setting("MessageLinkEmbeds").switch(true);
    app.store(
        "channels",
        &key(0, 8_000),
        &json!({ "id": "8000", "type": 1, "recipient_ids": ["77"] }),
    );
    app.store(
        "users",
        &format!("{:020}", 77),
        &json!({ "id": "77", "username": "her", "global_name": "Her", "avatar": "a_1" }),
    );
    app.cache(&Message::new(1).in_channel(8_000).saying("hi"));
    let holder = Message::new(100)
        .in_channel(HERE)
        .saying("||http://discord.com/channels/@me/8000/1||");
    app.gateway(Event::MessageCreate, &holder);
    second(app);
    let edited = app.edited().expect("the host takes the preview");
    let author = &edited.embeds()[0]["author"];
    assert_eq!(author["name"], "Direct Message - @Her");
    assert_eq!(
        author["icon_url"],
        "https://cdn.discordapp.com/avatars/77/a_1.png?size=64"
    );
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
    app.refuse(ROWS);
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
        "**Her**\noriginal 1"
    );
});

fn on_screen(app: &App, channel: u64, mut message: Value) {
    message["channel_id"] = json!(channel.to_string());
    let id = message["id"].as_str().unwrap().parse().unwrap();
    app.store("messages", &key(channel, id), &message);
}

scenario!(
    links_on_screen_get_previews_right_after_turning_it_on,
    |app| {
        server(app, READABLE);
        app.refuse(ROWS);
        let here = app.server().channel().open().id();
        for (id, channel, linked) in [(100, here, 1), (101, here + 1, 2)] {
            let mut message = original(id);
            message["content"] = json!(url(linked));
            on_screen(app, channel, message);
        }
        app.answer(request(1), 200, &json!([original(1)]));

        app.setting("MessageLinkEmbeds").switch(true);
        for _ in 0..3 {
            second(app);
        }

        let edited = app
            .edited()
            .expect("the message on screen gets its preview");
        assert_eq!(edited.id(), Some(100));
        assert_eq!(edited.embeds()[0]["description"], "**Her**\noriginal 1");
        assert_eq!(app.requests(), [request(1)]);
    }
);

scenario!(
    links_on_screen_get_tooltips_right_after_turning_it_on,
    |app| {
        server(app, READABLE);
        let here = app.server().channel().open().id();
        let mut message = original(100);
        message["content"] = json!(url(1));
        on_screen(app, here, message);
        let mut answer = reply(101, 2, None);
        answer["message_reference"]["channel_id"] = json!(here.to_string());
        on_screen(app, here, answer);
        app.answer(request(1), 200, &json!([original(1)]));

        app.setting("ValidReply").switch(true);
        app.setting("MessageLinkTooltip").switch(true);
        assert_eq!(tooltip(app, Decoration::LinkTooltip, 1), None);
        second(app);
        assert_eq!(
            app.requests(),
            [],
            "nothing loads before the pointer is there"
        );

        for _ in 0..3 {
            point(app, 1);
            second(app);
        }
        assert_eq!(
            tooltip(app, Decoration::LinkTooltip, 1).as_deref(),
            Some("Her\noriginal 1")
        );
        assert_eq!(app.requests(), [request(1)]);
    }
);

scenario!(previews_on_screen_follow_their_settings, |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    second(app);
    let shown = || app.edited().unwrap().embeds().to_vec();
    assert!(shown()[0].get("description").is_none());

    app.setting("automodEmbeds").pick("always");
    assert_eq!(shown()[0]["description"], "**Her**\noriginal 1");

    app.setting("idList").text(&THERE.to_string());
    assert_eq!(shown().len(), 0);

    app.setting("idList").text("");
    assert_eq!(shown().len(), 1);
    assert_eq!(app.requests(), [request(1)]);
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
    assert_eq!(app.edited().unwrap().titles(), ["", "A video"]);

    let update = app.receive(Event::MessageUpdate, &message()).unwrap();
    assert_eq!(update.titles(), ["", "A video"], "never twice");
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
    assert_eq!(app.tweaks(), [Tweak::SpotifyEmbedVolume(33)]);

    app.setting("volume").number(250.0);
    assert_eq!(app.tweaks(), [Tweak::SpotifyEmbedVolume(100)]);

    app.setting("FixSpotifyEmbeds").switch(false);
    assert_eq!(app.tweaks(), []);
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

const FRESH: u64 = 9_000;

fn reply(id: u64, original: u64, carried: Option<&Value>) -> Value {
    let mut reply = json!({
        "id": id.to_string(),
        "channel_id": THERE.to_string(),
        "guild_id": GUILD.to_string(),
        "type": 19,
        "content": "yes",
        "timestamp": "2026-12-22T10:00:00.000000+00:00",
        "author": { "id": "78", "username": "him", "global_name": null, "avatar": null },
        "mentions": [],
        "attachments": [],
        "embeds": [],
        "message_reference": {
            "type": 0,
            "message_id": original.to_string(),
            "channel_id": THERE.to_string(),
            "guild_id": GUILD.to_string(),
        },
    });
    if let Some(carried) = carried {
        reply["referenced_message"] = carried.clone();
    }
    reply
}

fn tooltip(app: &App, place: Decoration, id: u64) -> Option<String> {
    let drawn = app.decorations(place, id);
    Some(drawn.first()?.pieces.first()?.text.clone())
}

fn point(app: &App, id: u64) {
    let _ = tooltip(app, Decoration::MessageEmbed, id);
}

fn links(names: &[&str]) -> Vec<Tweak> {
    names
        .iter()
        .map(|name| Tweak::Link(name.parse::<Link>().unwrap()))
        .collect()
}

scenario!(missing_reply_is_fetched_once, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    let mut message = original(1);
    message["content"] = json!("look at https://example.com/a");
    message["embeds"] = json!([{ "type": "link", "url": "https://example.com/a" }]);
    app.answer(request(1), 200, &json!([message]));
    for id in [FRESH, FRESH + 1] {
        app.event("MESSAGE_CREATE", &reply(id, 1, None));
        point(app, 1);
        second(app);
        let taken = app
            .took()
            .into_iter()
            .filter(|taken| taken.answered().is_object())
            .collect::<Vec<_>>();
        assert_eq!(taken.len(), 1, "each reply gets its original once");
        assert_eq!(taken[0].id(), Some(id));
        assert_eq!(taken[0].answered()["id"], "1");
        assert_eq!(taken[0].answered()["content"], "look at example.com/a");
        assert_eq!(taken[0].answered()["embeds"], json!([]));
    }
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(a_missing_reply_waits_until_it_is_pointed_at, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    assert_eq!(app.tweaks(), links(&["load-pointed-replies"]));
    app.answer(request(1), 200, &json!([original(1)]));
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, None));
    app.event("MESSAGE_CREATE", &reply(FRESH + 1, 2, None));
    for _ in 0..3 {
        second(app);
    }
    assert_eq!(app.requests(), []);

    point(app, 1);
    second(app);
    assert_eq!(app.requests(), [request(1)]);

    app.setting("ValidReply").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_missing_reply_in_the_cache_needs_no_pointer, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    app.cache(&Message::new(1).in_channel(THERE).saying("kept here"));
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, None));
    second(app);
    let filled = app
        .took()
        .into_iter()
        .any(|taken| taken.id() == Some(FRESH) && taken.answered().is_object());
    assert!(filled);
    assert_eq!(app.requests(), []);
});

scenario!(a_tooltip_keeps_age_restricted_messages_back, |app| {
    server(app, READABLE);
    app.store(
        "channels",
        &key(GUILD, THERE),
        &json!({
            "id": THERE.to_string(),
            "guild_id": GUILD.to_string(),
            "type": 0,
            "name": "there",
            "nsfw": true,
            "permission_overwrites": [],
        }),
    );
    app.setting("MessageLinkTooltip").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    point(app, 1);
    second(app);
    assert_eq!(app.requests(), [request(1)]);
    for place in [Decoration::LinkTooltip, Decoration::MessageEmbed] {
        assert_eq!(tooltip(app, place, 1), None);
    }
});

scenario!(a_reply_to_a_deleted_message_says_so, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    app.answer(request(1), 200, &json!([original(2)]));
    for id in [FRESH, FRESH + 1] {
        app.event("MESSAGE_CREATE", &reply(id, 1, None));
        point(app, 1);
        second(app);
        let told = app
            .took()
            .into_iter()
            .filter(|taken| taken.id() == Some(id));
        assert_eq!(told.count(), 1, "Discord hears that the original is gone");
    }
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(a_reply_discord_knows_is_left_alone, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, Some(&original(1))));
    app.event("MESSAGE_CREATE", &reply(FRESH + 1, 2, Some(&Value::Null)));
    second(app);
    assert_eq!(app.requests(), []);
});

scenario!(a_missing_reply_that_fails_is_not_asked_again, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    app.reply(request(1), 404);
    for id in 0..3 {
        app.event("MESSAGE_CREATE", &reply(FRESH + id, 1, None));
        point(app, 1);
        second(app);
    }
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(a_reply_in_a_hidden_channel_is_never_asked, |app| {
    server(app, "0");
    app.setting("ValidReply").switch(true);
    app.setting("MessageLinkTooltip").switch(true);
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, None));
    point(app, 1);
    second(app);
    assert_eq!(tooltip(app, Decoration::ReplyTooltip, 1), None);
    assert_eq!(app.requests(), []);
});

scenario!(replies_tooltips_and_previews_share_one_pace, |app| {
    server(app, READABLE);
    for toggle in ["ValidReply", "MessageLinkTooltip", "MessageLinkEmbeds"] {
        app.setting(toggle).switch(true);
    }
    for message in 1..=9 {
        app.answer(request(message), 200, &json!([original(message)]));
    }
    let mut clock = ModuleClock::start();
    app.gateway(Event::MessageCreate, &holding(100, 1..=3));
    for at in 4..=6 {
        app.event("MESSAGE_CREATE", &reply(FRESH + at, at, None));
    }
    app.gateway(Event::MessageCreate, &holding(101, 7..=9));
    for at in 1..=9 {
        point(app, at);
        clock.check_pace(app);
    }
    for _ in 0..30 {
        clock.elapse(app, Duration::from_millis(500));
        clock.check_pace(app);
    }
    assert_eq!(app.requests().len(), 9, "each message is loaded once");
});

scenario!(one_rate_limit_holds_every_request, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    app.setting("MessageLinkEmbeds").switch(true);
    app.answer(request(1), 429, &json!({ "retry_after": 5.0 }));
    app.answer(request(2), 200, &json!([original(2)]));
    let mut clock = ModuleClock::start();
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, None));
    point(app, 1);
    app.gateway(Event::MessageCreate, &holding(100, [2]));
    assert_eq!(app.requests(), [request(1)]);
    app.answer(request(1), 200, &json!([original(1)]));
    for _ in 0..8 {
        clock.elapse(app, Duration::from_millis(500));
        assert!(app.requests().len() == 1 || clock.passed() >= Duration::from_secs(5));
    }
    for _ in 0..5 {
        second(app);
    }
    assert_eq!(app.requests().len(), 3);
});

scenario!(tooltips_bring_the_message_itself, |app| {
    server(app, READABLE);
    app.setting("MessageLinkTooltip").switch(true);
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, Some(&original(1))));
    let row = |id| {
        let row = tooltip(app, Decoration::MessageEmbed, id)?;
        serde_json::from_str::<Value>(&row).ok()
    };
    assert_eq!(
        row(1).expect("the reply carried it")["content"],
        "original 1"
    );

    app.answer(request(2), 200, &json!([original(2)]));
    app.gateway(Event::MessageCreate, &holding(100, [2]));
    point(app, 2);
    second(app);
    assert_eq!(row(2).expect("it was loaded")["content"], "original 2");

    app.setting("MessageLinkTooltip").switch(false);
    assert_eq!(app.decorations(Decoration::MessageEmbed, 2), []);
});

scenario!(tooltip_loads_a_linked_message_once, |app| {
    server(app, READABLE);
    app.setting("MessageLinkTooltip").switch(true);
    app.answer(request(1), 200, &json!([original(1)]));
    app.gateway(Event::MessageCreate, &holding(100, [1]));
    assert_eq!(tooltip(app, Decoration::LinkTooltip, 1), None);
    second(app);
    assert_eq!(
        app.requests(),
        [],
        "nothing loads before the pointer is there"
    );
    for _ in 0..3 {
        point(app, 1);
        second(app);
    }
    assert_eq!(
        tooltip(app, Decoration::LinkTooltip, 1).as_deref(),
        Some("Her\noriginal 1")
    );
    assert_eq!(app.requests(), [request(1)]);
});

scenario!(a_reply_brings_its_own_tooltip, |app| {
    server(app, "0");
    app.setting("MessageLinkTooltip").switch(true);
    let mut message = original(1);
    message["content"] = json!("<@77> ||secret||");
    message["mentions"] = json!([{ "id": "77", "username": "her", "global_name": "Her" }]);
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, Some(&message)));
    assert_eq!(
        tooltip(app, Decoration::ReplyTooltip, 1).as_deref(),
        Some("Her\n@Her (spoiler)")
    );
    assert_eq!(app.requests(), []);
    app.event(
        "MESSAGE_DELETE",
        &json!({ "id": "1", "channel_id": THERE.to_string(), "guild_id": GUILD.to_string() }),
    );
    assert_eq!(tooltip(app, Decoration::ReplyTooltip, 1), None);
});

scenario!(tooltip_switches_follow_settings, |app| {
    server(app, READABLE);
    let message = original(1);
    let shows = || {
        app.event("MESSAGE_CREATE", &reply(FRESH, 1, Some(&message)));
        [Decoration::LinkTooltip, Decoration::ReplyTooltip]
            .map(|place| !app.decorations(place, 1).is_empty())
    };
    assert_eq!(shows(), [false, false]);
    app.setting("MessageLinkTooltip").switch(true);
    assert_eq!(shows(), [true, true]);
    app.setting("onLink").switch(false);
    assert_eq!(shows(), [false, true]);
    app.setting("onReply").switch(false);
    assert_eq!(shows(), [false, false]);
    app.setting("onLink").switch(true);
    assert_eq!(shows(), [true, false]);
    app.setting("MessageLinkTooltip").switch(false);
    assert_eq!(shows(), [false, false]);
});

scenario!(previews_off_keeps_the_other_requests, |app| {
    server(app, READABLE);
    app.setting("ValidReply").switch(true);
    app.setting("MessageLinkEmbeds").switch(true);
    for message in 1..=4 {
        app.answer(request(message), 200, &json!([original(message)]));
    }
    app.gateway(Event::MessageCreate, &holding(100, [1, 2, 3]));
    app.event("MESSAGE_CREATE", &reply(FRESH, 4, None));
    point(app, 4);
    app.setting("MessageLinkEmbeds").switch(false);
    for _ in 0..6 {
        second(app);
    }
    let asked = app.requests();
    assert!(asked.contains(&request(4)));
    assert!(!asked.contains(&request(3)), "{asked:?}");
});

scenario!(reply_stamp_follows_its_setting, |app| {
    app.setting("ReplyTimestamp").switch(true);
    assert_eq!(app.tweaks(), links(&["reply-timestamps"]));
    app.setting("ReplyTimestamp").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(sent_message_links_lose_ptb, |app| {
    let ptb = "https://ptb.discord.com/channels/1/2/3";
    assert_eq!(app.send(ptb).as_deref(), Some(ptb));
    app.setting("NormalizeMessageLinks").switch(true);
    assert_eq!(
        app.send(ptb).as_deref(),
        Some("https://discord.com/channels/1/2/3")
    );
    assert_eq!(app.send("hello").as_deref(), Some("hello"));
    app.setting("NormalizeMessageLinks").switch(false);
    assert_eq!(app.send(ptb).as_deref(), Some(ptb));
});

scenario!(apps_open_only_with_their_switch, |app| {
    app.setting("OpenInApp").switch(true);
    assert_eq!(app.tweaks().len(), 7, "every app is on at first");
    for other in ["steam", "epic", "tidal", "itunes", "vrcx"] {
        app.setting(other).switch(false);
    }
    assert_eq!(
        app.tweaks(),
        links(&["open-in-app-spotify", "open-in-app-telegram"])
    );
    app.setting("spotify").switch(false);
    assert_eq!(app.tweaks(), links(&["open-in-app-telegram"]));
    app.setting("OpenInApp").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(programs_need_their_own_switch, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting("AlwaysTrust").switch(true);
    assert_eq!(app.tweaks(), links(&["skip-link-warning"]));
    app.setting("file").switch(true);
    assert_eq!(
        app.tweaks(),
        links(&["skip-file-warning", "skip-link-warning"])
    );
    app.setting("domain").switch(false);
    assert_eq!(app.tweaks(), [], "programs never go without websites");
    app.setting("AlwaysTrust").switch(false);
    app.setting("domain").switch(true);
    assert_eq!(app.tweaks(), []);
});

scenario!(
    programs_too_is_unavailable_without_the_blocked_check,
    |app| {
        let described = || {
            phoenix_runtime::plugins()
                .into_iter()
                .find(|plugin| plugin.name == "links-embeds")
                .unwrap()
                .settings
                .into_iter()
                .find(|setting| setting.key == "file")
                .and_then(|setting| setting.description)
                .unwrap()
        };
        assert!(described().starts_with("Files that can harm your PC"));
        app.refuse("skip-file-warning");
        app.restart();
        assert!(described().starts_with("Not available on this Discord version"));
        app.setting("AlwaysTrust").switch(true);
        app.setting("file").switch(true);
        assert_eq!(app.tweaks(), links(&["skip-link-warning"]));
        assert!(!app.stored().contains("so links open as before"));
    }
);

scenario!(the_picked_engine_searches, |app| {
    app.setting("ReplaceGoogleSearch").switch(true);
    app.setting("replacementEngine").pick("Kagi");
    assert_eq!(app.tweaks(), links(&["search-engine-kagi"]));
    assert!(!app.has_menu_row(MenuTarget::Message, SEARCH));
    app.setting("replacementEngine").pick("custom");
    assert!(
        app.has_menu_row(MenuTarget::Message, SEARCH),
        "all of them without an address"
    );
    app.setting("customEngineURL")
        .text("http://example.com/?q=");
    assert!(app.has_menu_row(MenuTarget::Message, SEARCH));
    app.setting("customEngineURL")
        .text("https://example.com/?q=");
    assert_eq!(
        app.tweaks(),
        links(&["search-engine-https://example.com/?q="])
    );
    app.setting("customEngineName").text("Mine");
    assert_eq!(
        app.tweaks(),
        links(&["search-engine-https://example.com/?q= Mine"])
    );
});

const SEARCH: &str = "Search Text";

scenario!(search_text_offers_every_engine, |app| {
    assert!(!app.has_menu_row(MenuTarget::Message, SEARCH));
    app.setting("ReplaceGoogleSearch").switch(true);
    let place = app.action_labeled(SEARCH).place();
    assert_eq!(place, "instead-search-only".parse().ok());

    let picked = Message::new(900).saying("what is this");
    app.action_labeled(SEARCH).press_row(0, &picked);
    app.setting("customEngineURL")
        .text("https://example.com/?q=");
    app.action_labeled(SEARCH).press_row(12, &picked);
    assert_eq!(
        app.opened(),
        [
            "https://www.google.com/search?q=what%20is%20this",
            "https://example.com/?q=what%20is%20this",
        ]
    );

    app.setting("ReplaceGoogleSearch").switch(false);
    assert!(!app.has_menu_row(MenuTarget::Message, SEARCH));
});

scenario!(colors_follow_their_lines, |app| {
    app.setting("UrlHighlighter").switch(true);
    assert_eq!(app.tweaks(), []);
    app.setting("patterns")
        .text("*.example.com #ff0000\nno-color.example\n #123456\ngithub #00FF00");
    let colors = [
        "link-color-eb7396-no-color.example",
        "link-color-ff0000-*.example.com",
        "link-color-00ff00-github",
    ];
    assert_eq!(app.tweaks(), links(&colors));
    app.setting("boldUrls").switch(true);
    app.setting("highlightEmbeds").switch(true);
    assert_eq!(
        app.tweaks(),
        links(
            &[
                &["link-colors-bold"],
                &colors[..],
                &["link-colors-everywhere"]
            ]
            .concat()
        )
    );
    app.setting("patterns").text("");
    assert_eq!(app.tweaks(), []);
});

scenario!(missing_link_hooks_keep_the_rest, |app| {
    for switch in [
        "open-in-app-spotify",
        "skip-link-warning",
        "search-engine-duckduckgo",
        "reply-timestamps",
        "load-pointed-replies",
        "link-color-ffffff-example.com",
    ] {
        app.refuse(switch);
    }
    for toggle in [
        "OpenInApp",
        "AlwaysTrust",
        "ReplaceGoogleSearch",
        "ReplyTimestamp",
        "ValidReply",
        "UrlHighlighter",
        "NormalizeMessageLinks",
    ] {
        app.setting(toggle).switch(true);
    }
    assert_eq!(app.tweaks(), []);
    let stored = app.stored();
    assert!(stored.contains("so links open as before"));
    assert!(stored.contains("so it stays"));
    assert!(stored.contains("so it shows no time"));
    assert!(stored.contains("so missing ones stay missing"));
    assert!(stored.contains("so they keep their color"));
    assert_eq!(
        app.send("https://ptb.discord.com/channels/1/2/3")
            .as_deref(),
        Some("https://discord.com/channels/1/2/3")
    );
});

scenario!(tooltips_and_previews_leave_out_blocked_people, |app| {
    server(app, READABLE);
    app.setting("MessageLinkTooltip").switch(true);
    app.setting("MessageLinkEmbeds").switch(true);
    app.change(Change::Blocked { user: 77 });
    app.event("MESSAGE_CREATE", &reply(FRESH, 1, Some(&original(1))));
    app.answer(request(2), 200, &json!([original(2)]));
    app.gateway(Event::MessageCreate, &holding(100, [2]));
    second(app);

    assert_eq!(
        tooltip(app, Decoration::ReplyTooltip, 1).as_deref(),
        Some("From someone you blocked or ignored")
    );
    for message in [1, 2] {
        assert_eq!(tooltip(app, Decoration::MessageEmbed, message), None);
    }
    assert!(app.edited().is_none(), "no preview either");
    assert_eq!(app.requests(), [request(2)], "pointing asks no second time");

    app.change(Change::Forgiven { user: 77 });
    assert_eq!(
        tooltip(app, Decoration::ReplyTooltip, 1).as_deref(),
        Some("Her\noriginal 1")
    );
    assert!(app.edited().is_some(), "the preview comes with them");
});

scenario!(what_is_pointed_at_loads_before_what_waits, |app| {
    server(app, READABLE);
    app.setting("MessageLinkTooltip").switch(true);
    app.setting("MessageLinkEmbeds").switch(true);
    for message in 1..=4 {
        app.answer(request(message), 200, &json!([original(message)]));
    }
    let mut clock = ModuleClock::start();
    app.gateway(Event::MessageCreate, &holding(100, 1..=3));
    app.gateway(Event::MessageCreate, &holding(101, [4]));
    assert_eq!(app.requests().len(), 1);
    let waiting = 3;
    point(app, waiting);
    for _ in 0..10 {
        clock.elapse(app, Duration::from_millis(500));
        clock.check_pace(app);
    }
    let asked = app.requests();
    assert_eq!(asked[1], request(waiting), "{asked:?}");
    assert_eq!(asked.len(), 4, "nothing loads twice");
});

scenario!(who_reacted_and_previews_share_one_pace, beside: "expressions", |app| {
    server(app, READABLE);
    app.setting("MessageLinkEmbeds").switch(true);
    app.setting_of("expressions", "WhoReacted").switch(true);
    for message in 1..=3 {
        app.answer(request(message), 200, &json!([original(message)]));
    }
    let mut reacted = json!({
        "id": "50",
        "channel_id": HERE.to_string(),
        "guild_id": GUILD.to_string(),
        "content": "look",
        "author": { "id": "77", "username": "her", "global_name": "Her", "avatar": null },
        "attachments": [],
        "embeds": [],
    });
    reacted["reactions"] = json!([{
        "emoji": { "id": null, "name": "\u{1f44d}" },
        "count": 2,
        "count_details": { "burst": 0, "normal": 2 },
    }]);
    app.store("messages", &format!("{HERE:020}:{:020}", 50), &reacted);
    let reactors = Api::Other {
        method: Method::Get,
        path: format!("/channels/{HERE}/messages/50/reactions/%F0%9F%91%8D?limit=10&type=0"),
    };
    app.answer(reactors.clone(), 200, &json!([]));
    let mut clock = ModuleClock::start();
    app.gateway(Event::MessageCreate, &holding(100, 1..=3));
    for _ in 0..30 {
        let _ = app.decorations(Decoration::ReactionPill, 50);
        clock.elapse(app, Duration::from_millis(200));
        clock.check_pace(app);
    }
    let asked = app.requests();
    assert!(asked.contains(&reactors) && asked.len() >= 3, "{asked:?}");
});
