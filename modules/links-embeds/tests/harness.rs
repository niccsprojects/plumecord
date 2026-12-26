use std::time::{Duration, Instant};

use phoenix_runtime::links::Link;
use phoenix_runtime::{Decoration, MenuTarget, Tweak};
use plugin_harness::{Api, App, Change, Event, Message, Method, scenario};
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
