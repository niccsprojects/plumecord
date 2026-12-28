use std::time::Duration;

use phoenix_runtime::{Decoration, MenuTarget, Tweak, message_alerts};
use plugin_harness::{App, scenario};
use serde_json::json;

scenario!(counts_only_the_open_account_by_default, |app| {
    assert_eq!(app.tweaks(), [Tweak::OpenAccountBadge]);
});

const NOTIFIER: &str = "RelationshipNotifier";

const ANNA: u64 = 1_001;
const BEN: u64 = 1_002;
const CLUB: u64 = 2_001;
const CREW: u64 = 3_001;
const SETTLED: Duration = Duration::from_secs(70);

fn key(id: u64) -> String {
    format!("{id:020}")
}

fn person(app: &App, id: u64, name: &str, kind: u8) {
    let id_text = id.to_string();
    app.store(
        "users",
        &key(id),
        &json!({ "id": id_text, "username": name, "avatar": "a1" }),
    );
    app.store(
        "relationships",
        &key(id),
        &json!({ "id": id_text, "user_id": id_text, "type": kind }),
    );
}

fn server(app: &App, id: u64, name: &str) {
    app.store(
        "guilds",
        &key(id),
        &json!({ "properties": { "name": name, "icon": "b2" } }),
    );
}

fn group(app: &App, id: u64, kind: u8) {
    app.store(
        "channels",
        &format!("{:020}:{id:020}", 0),
        &json!({ "id": id.to_string(), "type": kind, "recipient_ids": [ANNA.to_string()] }),
    );
}

fn told(app: &App) -> Vec<String> {
    app.banners()
        .into_iter()
        .map(|banner| banner.body)
        .collect()
}

fn started(app: &App) {
    person(app, ANNA, "anna", 1);
    person(app, BEN, "ben", 3);
    server(app, CLUB, "Club");
    group(app, CREW, 3);
    app.setting(NOTIFIER).switch(true);
    app.elapse(SETTLED);
    assert_eq!(
        told(app),
        Vec::<String>::new(),
        "the first look only learns"
    );
}

scenario!(a_friend_who_removes_you_is_told_once, |app| {
    started(app);
    person(app, ANNA, "anna", 0);
    app.event(
        "RELATIONSHIP_REMOVE",
        &json!({ "id": ANNA.to_string(), "type": 1 }),
    );
    app.elapse(SETTLED);
    assert_eq!(told(app), ["You are no longer friends with anna"]);
    let link = app.banners().remove(0).link;
    assert_eq!(link, Some(format!("https://discord.com/users/{ANNA}")));

    app.restart();
    app.elapse(SETTLED);
    assert_eq!(told(app).len(), 1, "nothing twice after a restart");
    assert!(app.requests().is_empty(), "nothing is asked of Discord");
});

scenario!(what_happened_while_away_is_told_after_the_start, |app| {
    started(app);
    app.stop();
    person(app, ANNA, "anna", 0);
    person(app, BEN, "ben", 0);
    group(app, CREW, 1);
    app.start();
    app.elapse(SETTLED);
    assert_eq!(
        told(app),
        [
            "You are no longer friends with anna",
            "The friend request from ben is gone",
            "You are no longer in anna",
        ]
    );
    let links = app.banners().into_iter().map(|banner| banner.link);
    assert!(
        links.into_iter().all(|link| link.is_some()),
        "Windows hears only of banners with a link, an empty one for none to open"
    );
});

scenario!(what_you_do_yourself_stays_quiet, |app| {
    started(app);
    app.answered("DELETE", &format!("/users/@me/relationships/{ANNA}"), 204);
    person(app, ANNA, "anna", 0);
    app.event(
        "RELATIONSHIP_REMOVE",
        &json!({ "id": ANNA.to_string(), "type": 1 }),
    );
    app.answered("DELETE", &format!("/channels/{CREW}?silent=true"), 200);
    group(app, CREW, 1);
    app.event(
        "CHANNEL_DELETE",
        &json!({ "id": CREW.to_string(), "type": 3 }),
    );
    person(app, BEN, "ben", 1);
    app.event(
        "RELATIONSHIP_ADD",
        &json!({ "id": BEN.to_string(), "type": 1 }),
    );
    app.elapse(SETTLED);
    assert_eq!(told(app), Vec::<String>::new());
});

scenario!(another_accounts_news_is_not_told, |app| {
    started(app);
    app.event(
        "RELATIONSHIP_REMOVE",
        &json!({ "id": ANNA.to_string(), "type": 1 }),
    );
    app.event("GUILD_DELETE", &json!({ "id": CLUB.to_string() }));
    app.elapse(SETTLED);
    assert_eq!(told(app), Vec::<String>::new());
});

scenario!(a_cleared_cache_is_not_a_loss, |app| {
    person(app, ANNA, "anna", 1);
    person(app, BEN, "ben", 1);
    app.setting(NOTIFIER).switch(true);
    app.elapse(SETTLED);
    person(app, ANNA, "anna", 0);
    person(app, BEN, "ben", 0);
    app.restart();
    app.elapse(SETTLED);
    assert_eq!(told(app), Vec::<String>::new());
    person(app, ANNA, "anna", 1);
    app.restart();
    app.elapse(SETTLED);
    assert_eq!(told(app), ["You are no longer friends with ben"]);
});

scenario!(switching_it_off_forgets_the_lists, |app| {
    started(app);
    assert!(app.stored().contains("anna"));
    app.setting(NOTIFIER).switch(false);
    assert!(!app.stored().contains("anna"));
    person(app, ANNA, "anna", 0);
    app.setting(NOTIFIER).switch(true);
    app.elapse(SETTLED);
    assert_eq!(told(app), Vec::<String>::new());
});

const SESSIONS: &str = "BetterSessions";

const DESK: u64 = 0xE71F_A219_0541_574B;
const PHONE: u64 = 12;
const USED: u64 = 1_798_122_972_000;

fn draw_desk(app: &App) {
    app.show_device(DESK, "Windows", "Discord Client", USED);
    let _ = app.decorations(Decoration::DeviceRow, DESK);
}

fn draw_phone(app: &App) {
    app.show_device(PHONE, "iOS", "Mobile Safari", USED);
    let _ = app.decorations(Decoration::DeviceRow, PHONE);
}

fn parts(app: &App, id: u64) -> Vec<String> {
    app.decorations(Decoration::DeviceRow, id)
        .into_iter()
        .flat_map(|drawn| drawn.pieces)
        .map(|piece| piece.text)
        .collect()
}

fn part(app: &App, id: u64, name: &str) -> Option<String> {
    parts(app, id)
        .iter()
        .find_map(|part| part.strip_prefix(&format!("{name} ")).map(str::to_owned))
}

fn is_new(app: &App, id: u64) -> bool {
    part(app, id, "badge").as_deref() == Some("NEW")
}

fn two_devices(app: &App) {
    app.setting(SESSIONS).switch(true);
    draw_desk(app);
    draw_phone(app);
}

scenario!(devices_are_left_alone_until_switched_on, |app| {
    draw_desk(app);
    assert_eq!(parts(app, DESK), Vec::<String>::new());
});

scenario!(devices_show_their_colors_time_and_what_is_new, |app| {
    two_devices(app);
    let look = |id: u64| {
        let icon = app.decorations(Decoration::DeviceRow, id)[0].pieces[0].clone();
        assert_eq!(icon.text, "icon");
        (icon.color, icon.icons[0].frames[0].clone())
    };
    let (desk, discord) = look(DESK);
    let (phone, safari) = look(PHONE);
    assert_eq!((desk, phone), (Some(0x55_A6EF), None));
    assert_ne!(discord, safari);
    let time = part(app, DESK, "time").expect("the exact time");
    assert!(time.contains("2026") && time.contains(":36:12"), "{time}");
    assert_eq!(part(app, DESK, "button").as_deref(), Some("Rename"));
    assert!(is_new(app, DESK) && is_new(app, PHONE));
    assert_eq!(part(app, DESK, "name"), None);
    assert!(app.requests().is_empty(), "nothing is asked of Discord");
});

const NOBODY: [u64; 0] = [];

fn user(id: u64, name: &str) -> serde_json::Value {
    json!({
        "id": id.to_string(),
        "username": name,
        "global_name": null,
        "discriminator": "0",
        "avatar": null,
    })
}

fn message(id: u64, author: u64) -> serde_json::Value {
    json!({
        "id": id.to_string(),
        "type": 0,
        "channel_id": "501",
        "guild_id": CLUB.to_string(),
        "channel_type": 0,
        "author": user(author, "anna"),
        "content": "hi",
        "embeds": [],
        "mentions": [],
        "mention_roles": [],
        "mention_everyone": false,
    })
}

fn with(mut message: serde_json::Value, changes: serde_json::Value) -> serde_json::Value {
    let serde_json::Value::Object(changes) = changes else {
        panic!("changes are an object");
    };
    let fields = message.as_object_mut().expect("a message is an object");
    for (key, value) in changes {
        if value.is_null() {
            fields.remove(&key);
        } else {
            fields.insert(key, value);
        }
    }
    message
}

fn chat(id: u64, author: u64, channel: u64, kind: u8) -> serde_json::Value {
    with(
        message(id, author),
        json!({ "guild_id": null, "channel_id": channel.to_string(), "channel_type": kind }),
    )
}

fn mentioned(message: &serde_json::Value) -> Vec<u64> {
    message["mentions"]
        .as_array()
        .expect("mentions stay a list")
        .iter()
        .filter_map(|user| user["id"].as_str()?.parse().ok())
        .collect()
}

fn created(app: &App, message: &serde_json::Value) -> serde_json::Value {
    app.passed("MESSAGE_CREATE", message)
        .expect("no message is dropped")
}

fn reply(app: &App, id: u64, author: u64, pings: bool) -> serde_json::Value {
    let me = user(app.me(), "me");
    let mentions = if pings { json!([me]) } else { json!([]) };
    with(
        message(id, author),
        json!({
            "type": 19,
            "mentions": mentions,
            "referenced_message": { "id": "400", "author": me, "content": "first" },
        }),
    )
}

scenario!(a_silenced_person_mentions_nobody_here, |app| {
    app.setting("SilenceUsers").switch(true);
    let ping = |author| {
        with(
            message(601, author),
            json!({
                "mentions": [user(app.me(), "me"), user(BEN, "ben")],
                "mention_roles": ["71"],
                "mention_everyone": true,
            }),
        )
    };
    assert_eq!(
        created(app, &ping(ANNA)),
        ping(ANNA),
        "nobody is picked yet"
    );

    app.setting("mutedUserIds").text(&ANNA.to_string());
    let left = created(app, &ping(ANNA));
    assert_eq!(mentioned(&left), [BEN], "the names of others stay");
    assert_eq!(left["mention_roles"], json!([]));
    assert_eq!(left["mention_everyone"], json!(false));
    assert_eq!(left["content"], json!("hi"), "the message itself stays");
    assert_eq!(created(app, &ping(BEN)), ping(BEN));

    let edited = app
        .passed("MESSAGE_UPDATE", &ping(ANNA))
        .expect("edits arrive");
    assert_eq!(mentioned(&edited), [BEN]);

    app.behind(|| {
        let elsewhere = created(app, &ping(ANNA));
        assert_eq!(elsewhere, ping(ANNA), "another account keeps its pings");
    });
    app.setting("SilenceUsers").switch(false);
    assert_eq!(created(app, &ping(ANNA)), ping(ANNA));
    assert!(app.requests().is_empty(), "nothing is asked of Discord");
});

scenario!(a_right_click_silences_and_lasts, |app| {
    app.setting("SilenceUsers").switch(true);
    let ping = with(
        message(602, ANNA),
        json!({ "mentions": [user(app.me(), "me")] }),
    );
    let silence = app.menu_row(MenuTarget::User, "Silence pings");
    let hear = app.menu_row(MenuTarget::User, "Hear pings again");
    assert!(silence.shown_on(ANNA) && !hear.shown_on(ANNA));
    assert!(!silence.shown_on(app.me()), "nobody silences themselves");
    silence.press(ANNA);
    assert!(!silence.shown_on(ANNA) && hear.shown_on(ANNA));
    assert_eq!(mentioned(&created(app, &ping)), NOBODY);

    app.restart();
    assert_eq!(
        mentioned(&created(app, &ping)),
        NOBODY,
        "also after a restart"
    );
    app.menu_row(MenuTarget::User, "Hear pings again")
        .press(ANNA);
    assert_eq!(mentioned(&created(app, &ping)), [app.me()]);
});

scenario!(replies_ping_as_picked, |app| {
    app.setting("ReplyPingControl").switch(true);
    let me = app.me();
    let pings = |author, on| mentioned(&created(app, &reply(app, 611, author, on)));
    assert_eq!(pings(ANNA, true), NOBODY, "the original's default");
    assert_eq!(pings(ANNA, false), NOBODY);

    app.setting("replyPingWhitelist").text(&BEN.to_string());
    assert_eq!(pings(BEN, false), [me]);
    app.setting("alwaysPingOnReply").switch(true);
    app.setting("replyPingBlacklist").text(&BEN.to_string());
    assert_eq!(pings(ANNA, false), [me]);
    assert_eq!(pings(BEN, true), NOBODY, "never wins");

    let other = with(
        reply(app, 612, BEN, true),
        json!({ "referenced_message": { "id": "401", "author": user(ANNA, "anna") } }),
    );
    assert_eq!(created(app, &other), other, "an answer to somebody else");
    let unknown = with(
        reply(app, 613, BEN, true),
        json!({ "referenced_message": null }),
    );
    assert_eq!(created(app, &unknown), unknown, "Discord doesn't know it");

    app.setting("SilenceUsers").switch(true);
    app.setting("mutedUserIds").text(&ANNA.to_string());
    assert_eq!(pings(ANNA, false), NOBODY, "silence before every reply");
});

scenario!(a_chat_sounds_once_until_it_is_read, |app| {
    app.setting("OnePingPerDM").switch(true);
    assert!(app.tweaks().contains(&Tweak::MessageSound));
    let quiet = |id, author, channel, kind| {
        let left = created(app, &chat(id, author, channel, kind));
        assert_eq!(
            left,
            chat(id, author, channel, kind),
            "Discord sees no mark"
        );
        message_alerts::quiet(id)
    };
    assert!(!quiet(701, ANNA, 7, 1));
    assert!(quiet(702, ANNA, 7, 1));
    assert!(!quiet(703, BEN, 8, 1), "another chat");
    assert!(!quiet(704, ANNA, 9, 3));
    assert!(quiet(705, BEN, 9, 3), "groups too");

    app.event(
        "MESSAGE_ACK",
        &json!({ "channel_id": "7", "message_id": "702" }),
    );
    assert!(!quiet(706, ANNA, 7, 1), "read on another device");
    app.answered("POST", "/channels/7/messages/706/ack", 200);
    assert!(!quiet(707, ANNA, 7, 1), "read here");
    let _ = created(app, &chat(708, app.me(), 7, 1));
    assert!(!quiet(709, ANNA, 7, 1), "answered");

    app.setting("channelToAffect").pick("group_dm");
    assert!(!quiet(710, ANNA, 7, 1));
    assert!(quiet(711, ANNA, 9, 3));
    app.setting("ignoreUsers").text(&ANNA.to_string());
    assert!(!quiet(712, ANNA, 9, 3));
    app.behind(|| assert!(!quiet(713, BEN, 9, 3), "another account keeps its sound"));

    let server = created(app, &message(714, BEN));
    assert_eq!(server, message(714, BEN));
    assert!(!message_alerts::quiet(714), "servers stay as they are");
    assert!(app.requests().is_empty(), "nothing is asked of Discord");
});

fn keywords(app: &App, list: serde_json::Value) {
    let stored = json!({ "keywords": list }).to_string();
    app.restart_storing(&stored);
    app.setting("KeywordNotify").switch(true);
}

fn keyword(text: &str) -> serde_json::Value {
    json!({
        "text": text,
        "ignore_case": false,
        "whole_words": false,
        "ignore_bots": true,
        "only": [],
        "not": [],
        "only_wins": false,
    })
}

fn saying(id: u64, text: &str) -> serde_json::Value {
    with(message(id, ANNA), json!({ "content": text }))
}

fn known(app: &App) {
    app.store("users", &key(app.me()), &user(app.me(), "me"));
}

scenario!(a_keyword_pings_like_a_mention, |app| {
    known(app);
    keywords(
        app,
        json!([
            keyword("bird(?! seed)"),
            with(
                keyword("nix"),
                json!({ "ignore_case": true, "whole_words": true })
            ),
            keyword("("),
        ]),
    );
    let me = app.me();
    let pings = |id, text| mentioned(&created(app, &saying(id, text)));
    assert_eq!(pings(901, "a sunbird"), [me]);
    assert_eq!(pings(902, "a Bird"), NOBODY);
    assert_eq!(pings(903, "bird seed"), NOBODY);
    assert_eq!(pings(904, "about NIX."), [me]);
    assert_eq!(pings(905, "a phoenix (yes)"), NOBODY);

    let embed = with(
        message(906, ANNA),
        json!({ "embeds": [{ "fields": [{ "name": "a", "value": "one bird" }] }] }),
    );
    assert_eq!(mentioned(&created(app, &embed)), [me]);
    let bot = with(
        saying(907, "bird"),
        json!({ "author": with(user(ANNA, "anna"), json!({ "bot": true })) }),
    );
    assert_eq!(created(app, &bot), bot, "bots are left out");
    let own = with(saying(908, "bird"), json!({ "author": user(me, "me") }));
    assert_eq!(created(app, &own), own);
    app.behind(|| assert_eq!(pings(909, "bird"), NOBODY, "another account"));

    assert_eq!(
        told(app),
        Vec::<String>::new(),
        "Discord notifies by itself"
    );
    assert!(app.requests().is_empty(), "nothing is asked of Discord");
});

scenario!(silence_wins_over_a_keyword, |app| {
    known(app);
    keywords(app, json!([keyword("bird")]));
    app.setting("SilenceUsers").switch(true);
    app.setting("mutedUserIds").text(&ANNA.to_string());
    let ping = |id, text| {
        let mentions = json!({ "mentions": [user(app.me(), "me")] });
        mentioned(&created(app, &with(saying(id, text), mentions)))
    };
    assert_eq!(ping(921, "hi"), NOBODY);
    assert_eq!(ping(922, "bird"), NOBODY);
    app.elapse(Duration::from_secs(1));
    assert!(app.banners().is_empty(), "no banner either");
    app.setting("keywordMatches").press();
    let texts = app.page().texts().join("\n");
    assert!(texts.contains("bird"), "it still is among the matches: {texts}");
});

scenario!(a_slow_keyword_holds_nothing_up, |app| {
    known(app);
    keywords(app, json!([keyword("(a*)*\\1b"), keyword("(a|a)*c")]));
    let started = std::time::Instant::now();
    let long = saying(931, &"a".repeat(4_000));
    assert_eq!(created(app, &long), long);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(app.running());
});

scenario!(looking_at_a_keyword_changes_nothing_saved, |app| {
    let list = json!([
        {
            "text": "bird", "ignore_case": true, "whole_words": true, "ignore_bots": false,
            "only": [9, 7], "not": [ANNA, 8], "only_wins": true,
        },
        keyword("("),
        with(keyword(""), json!({ "not": [9] })),
    ]);
    known(app);
    keywords(app, list.clone());
    let saved = || {
        let stored: serde_json::Value = serde_json::from_str(&app.stored()).unwrap();
        stored["keywords"].clone()
    };
    let before = saved();
    app.setting("keywords").press();
    for part in 0..3 {
        app.page().press_part(part);
        app.page().press(0);
    }
    app.page().press_part(1);
    app.page().press(1);
    app.page().submit(0, "1984");
    app.page().press(0);
    app.page().press(0);
    app.page().press_part(0);
    app.page().submit(0, "birds");
    app.page().press(0);
    app.page().dismiss();
    let mut after = saved();
    assert_ne!(after, before);
    let as_list = |value: &serde_json::Value| -> serde_json::Value {
        value
            .as_str()
            .map_or_else(|| value.clone(), |text| serde_json::from_str(text).unwrap())
    };
    after = as_list(&after);
    after[0]["text"] = json!("bird");
    assert_eq!(after, list);
});
