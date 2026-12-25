use std::time::Duration;

use phoenix_runtime::{Chosen, Decoration, MenuTarget, Tweak, message_alerts};
use plugin_harness::{App, Read, scenario};
use serde_json::json;

scenario!(counts_only_the_open_account_by_default, |app| {
    assert_eq!(app.tweaks(), [Tweak::OpenAccountBadge]);
});

scenario!(counts_every_account_once_switched_off, |app| {
    app.setting("OpenAccountBadge").switch(false);

    assert_eq!(app.tweaks(), []);
});

scenario!(keeps_running_where_the_badge_cannot_be_narrowed, |app| {
    app.refuse("open-account-badge");
    app.restart();

    assert!(app.running());
    assert_eq!(app.tweaks(), []);
});

const NOTIFIER: &str = "RelationshipNotifier";

scenario!(the_first_toggle_of_a_module_that_is_off_turns_on, off, |app| {
    assert!(!app.running());

    app.turn_on_for(&["OpenAccountBadge"], NOTIFIER);

    assert!(app.running());
    assert!(app.switched_on(NOTIFIER));
    assert!(!app.switched_on("OpenAccountBadge"));
    assert_eq!(app.tweaks(), []);
});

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

scenario!(a_lost_role_is_told_by_its_name, |app| {
    app.store(
        "guilds",
        &key(CLUB),
        &json!({
            "properties": { "name": "Club", "icon": null },
            "roles": [{ "id": "71", "name": "Crew" }, { "id": "72", "name": "Guest" }],
        }),
    );
    app.store(
        "members",
        &format!("{}:{}", key(CLUB), key(app.me())),
        &json!({ "roles": ["71", "72"] }),
    );
    app.setting(NOTIFIER).switch(true);
    app.event(
        "GUILD_MEMBER_UPDATE",
        &json!({
            "guild_id": CLUB.to_string(),
            "user": { "id": app.me().to_string() },
            "roles": ["72"],
        }),
    );
    app.elapse(SETTLED);
    assert_eq!(told(app), ["You lost Crew in Club"]);
});

scenario!(a_role_you_take_off_yourself_stays_quiet, |app| {
    server(app, CLUB, "Club");
    app.store(
        "members",
        &format!("{}:{}", key(CLUB), key(app.me())),
        &json!({ "roles": ["71", "72", "73"] }),
    );
    app.setting(NOTIFIER).switch(true);
    let left = |roles: &[&str]| {
        app.event(
            "GUILD_MEMBER_UPDATE",
            &json!({
                "guild_id": CLUB.to_string(),
                "user": { "id": app.me().to_string() },
                "roles": roles,
            }),
        );
    };
    let me = app.me();
    app.answered("PATCH", &format!("/guilds/{CLUB}/members/{ANNA}"), 200);
    app.answered("PUT", &format!("/guilds/{CLUB}/onboarding-responses"), 403);
    left(&["71", "72"]);
    app.elapse(SETTLED);
    assert_eq!(told(app), ["You lost a role in Club"]);

    left(&["71"]);
    app.answered("PUT", &format!("/guilds/{CLUB}/onboarding-responses"), 200);
    app.elapse(SETTLED);
    assert_eq!(told(app).len(), 1);

    app.answered("DELETE", &format!("/guilds/{CLUB}/members/{me}/roles/71"), 204);
    left(&[]);
    app.elapse(SETTLED);
    assert_eq!(told(app).len(), 1);
});

scenario!(a_window_that_opens_late_loses_nothing, |app| {
    started(app);
    app.store(
        "guilds",
        &key(CLUB),
        &json!({
            "properties": { "name": "Club", "icon": null },
            "roles": [{ "id": "71", "name": "Crew" }],
        }),
    );
    app.store(
        "members",
        &format!("{}:{}", key(CLUB), key(app.me())),
        &json!({ "roles": ["71"] }),
    );
    person(app, ANNA, "anna", 0);
    app.start_before_the_window(|| {
        app.elapse(SETTLED);
        assert_eq!(told(app), Vec::<String>::new(), "no account yet");
    });
    app.elapse(SETTLED);
    assert_eq!(told(app), ["You are no longer friends with anna"]);
    app.event(
        "GUILD_MEMBER_UPDATE",
        &json!({
            "guild_id": CLUB.to_string(),
            "user": { "id": app.me().to_string() },
            "roles": [],
        }),
    );
    app.elapse(SETTLED);
    assert_eq!(told(app)[1..], ["You lost Crew in Club"]);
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

scenario!(away_and_sorts_can_be_left_out, |app| {
    started(app);
    app.setting("offlineRemovals").switch(false);
    app.stop();
    person(app, ANNA, "anna", 0);
    app.start();
    app.elapse(SETTLED);
    assert_eq!(told(app), Vec::<String>::new());

    app.setting("friendRequestCancels").switch(false);
    person(app, BEN, "ben", 0);
    app.event(
        "RELATIONSHIP_REMOVE",
        &json!({ "id": BEN.to_string(), "type": 3 }),
    );
    app.elapse(SETTLED);
    assert_eq!(told(app), Vec::<String>::new());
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

scenario!(a_refused_request_of_yours_excuses_nothing, |app| {
    started(app);
    app.answered("DELETE", &format!("/users/@me/relationships/{ANNA}"), 429);
    person(app, ANNA, "anna", 0);
    app.event(
        "RELATIONSHIP_REMOVE",
        &json!({ "id": ANNA.to_string(), "type": 1 }),
    );
    app.elapse(SETTLED);
    assert_eq!(told(app), ["You are no longer friends with anna"]);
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

scenario!(blocking_a_friend_is_not_a_loss, |app| {
    started(app);
    person(app, ANNA, "anna", 2);
    app.event(
        "RELATIONSHIP_REMOVE",
        &json!({ "id": ANNA.to_string(), "type": 1 }),
    );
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

scenario!(switching_off_the_last_toggle_forgets_the_lists, |app| {
    started(app);
    app.setting("OpenAccountBadge").switch(false);
    assert!(app.stored().contains("anna"));
    let module = "notifications-pings";
    phoenix_runtime::set_setting(module, NOTIFIER, Chosen::Switch(false));
    phoenix_runtime::set_enabled(module, false);
    assert!(!app.stored().contains("anna"));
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
const TABLET: u64 = 13;
const USED: u64 = 1_798_122_972_000;

fn draw_desk(app: &App) {
    app.show_device(DESK, "Windows", "Discord Client", USED);
    let _ = app.decorations(Decoration::DeviceRow, DESK);
}

fn draw_phone(app: &App) {
    app.show_device(PHONE, "iOS", "Mobile Safari", USED);
    let _ = app.decorations(Decoration::DeviceRow, PHONE);
}

fn draw_tablet(app: &App) {
    app.show_device(TABLET, "Android", "Discord Android", USED);
    let _ = app.decorations(Decoration::DeviceRow, TABLET);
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

fn settings_closed(app: &App) {
    app.press_decoration(Decoration::DeviceRow, 0, 1);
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

scenario!(new_goes_away_when_the_settings_close, |app| {
    two_devices(app);
    settings_closed(app);
    assert!(!is_new(app, DESK) && !is_new(app, PHONE));
    app.restart();
    draw_desk(app);
    draw_tablet(app);
    assert!(!is_new(app, DESK) && is_new(app, TABLET));
});

scenario!(a_device_gets_a_name_and_loses_it_again, |app| {
    two_devices(app);
    app.press_decoration(Decoration::DeviceRow, DESK, 0);
    assert_eq!(app.page().title(), "Rename");
    assert_eq!(app.page().buttons(), ["Reset Name", "Cancel", "Save"]);
    app.page().type_text(0, "Living room");
    app.page().press(1);
    assert!(!app.page_open());
    assert_eq!(part(app, DESK, "name"), None, "Cancel changes nothing");

    app.press_decoration(Decoration::DeviceRow, DESK, 0);
    app.page().submit(0, "Living room");
    assert!(!app.page_open());
    assert_eq!(part(app, DESK, "name").as_deref(), Some("Living room*"));
    assert!(!is_new(app, DESK) && is_new(app, PHONE));

    app.restart();
    assert_eq!(part(app, DESK, "name").as_deref(), Some("Living room*"));
    app.press_decoration(Decoration::DeviceRow, DESK, 0);
    assert_eq!(app.page().inputs(), ["Living room"]);
    app.page().press(0);
    app.page().press(2);
    assert_eq!(part(app, DESK, "name"), None);
    assert!(!is_new(app, DESK));
});

scenario!(a_device_that_is_gone_is_forgotten, |app| {
    two_devices(app);
    app.press_decoration(Decoration::DeviceRow, DESK, 0);
    app.page().submit(0, "Desk");
    settings_closed(app);
    assert!(app.stored().contains("Desk"));

    settings_closed(app);
    assert!(app.stored().contains("Desk"), "nothing was drawn");
    draw_tablet(app);
    settings_closed(app);
    assert!(app.stored().contains("Desk"), "a list of only strangers");

    draw_phone(app);
    draw_tablet(app);
    settings_closed(app);
    assert!(!app.stored().contains("Desk"));
    assert!(!is_new(app, PHONE));
});

scenario!(devices_stay_plain_where_the_row_is_unknown, |app| {
    app.refuse("device-row");
    app.setting(SESSIONS).switch(true);
    assert!(app.running());
    draw_desk(app);
    assert_eq!(parts(app, DESK), Vec::<String>::new());
});

const NOBODY: [u64; 0] = [];
const PINGS: Duration = Duration::from_secs(10);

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

scenario!(chats_unread_since_before_the_start_stay_quiet, |app| {
    for (channel, read) in [(7, "600"), (8, "690")] {
        app.store(
            "channels",
            &format!("{:020}:{channel:020}", 0),
            &json!({ "id": channel.to_string(), "type": 1, "last_message_id": "690" }),
        );
        app.store(
            "read_states",
            &key(channel),
            &json!({ "ack_message_id": read, "last_message_id": "690" }),
        );
    }
    app.setting("OnePingPerDM").switch(true);
    for (id, channel, quiet) in [(701, 7, true), (702, 8, false)] {
        let _ = created(app, &chat(id, ANNA, channel, 1));
        assert_eq!(message_alerts::quiet(id), quiet, "chat {channel}");
    }
    app.store(
        "read_states",
        &key(7),
        &json!({ "ack_message_id": "701", "last_message_id": "701" }),
    );
    app.elapse(PINGS);
    let _ = created(app, &chat(703, ANNA, 7, 1));
    assert!(!message_alerts::quiet(703), "the cache says it was read");
});

scenario!(one_ping_says_where_it_cannot_work, |app| {
    app.refuse("message-sound");
    app.setting("OnePingPerDM").switch(true);
    assert!(app.running());
    let _ = created(app, &chat(721, ANNA, 7, 1));
    let _ = created(app, &chat(722, ANNA, 7, 1));
    assert!(!message_alerts::quiet(722));
});

const IN_CHANNEL: &str = "\u{2068}anna\u{2069} (\u{2068}#general\u{2069}, \u{2068}Talk\u{2069})";
const IN_THREAD: &str = "\u{2068}anna\u{2069} (\u{2068}\"plans\"\u{2069}, \u{2068}general\u{2069})";

scenario!(a_notification_says_who_and_where, |app| {
    server(app, CLUB, "Club");
    app.setting("NotificationTitle").switch(true);
    assert!(app.tweaks().contains(&Tweak::MessageTitle));
    let title = |message: &serde_json::Value, discord| {
        assert_eq!(created(app, message), *message, "Discord sees no mark");
        let id = message["id"].as_str().and_then(|id| id.parse().ok());
        message_alerts::titled(id.expect("an id"), discord)
    };
    assert_eq!(
        title(&message(801, ANNA), IN_CHANNEL).as_deref(),
        Some("anna\n(#general, Club)")
    );
    let answer = |id, mentions| {
        with(
            message(id, ANNA),
            json!({
                "type": 19,
                "mentions": mentions,
                "referenced_message": { "id": "400", "author": user(BEN, "ben") },
            }),
        )
    };
    assert_eq!(
        title(&answer(802, json!([])), IN_CHANNEL).as_deref(),
        Some("anna replied to ben\n(#general, Club)")
    );
    let named = with(user(BEN, "ben"), json!({ "member": { "nick": "Benny" } }));
    assert_eq!(
        title(&answer(803, json!([named])), IN_CHANNEL).as_deref(),
        Some("anna replied to Benny\n(#general, Club)")
    );
    let thread = with(message(804, ANNA), json!({ "channel_type": 11 }));
    assert_eq!(
        title(&thread, IN_THREAD).as_deref(),
        Some("anna\n(plans in #general, Club)")
    );
    app.event(
        "GUILD_UPDATE",
        &json!({ "id": CLUB.to_string(), "name": "New Club" }),
    );
    assert_eq!(
        title(&message(805, ANNA), IN_CHANNEL).as_deref(),
        Some("anna\n(#general, New Club)")
    );

    assert_eq!(
        title(&chat(806, ANNA, 7, 1), "anna"),
        None,
        "Discord's is right"
    );
    let private = |id| {
        with(
            answer(id, json!([])),
            json!({ "guild_id": null, "channel_id": "7", "channel_type": 1 }),
        )
    };
    assert_eq!(
        title(&private(807), "anna").as_deref(),
        Some("anna replied to ben")
    );
    assert_eq!(
        title(&private(808), "New Message"),
        None,
        "hidden names stay so"
    );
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

scenario!(a_keyword_counts_only_where_it_should, |app| {
    known(app);
    keywords(
        app,
        json!([
            with(keyword("bird"), json!({ "only": [CLUB] })),
            with(keyword("fish"), json!({ "not": [501] })),
            with(keyword("cat"), json!({ "only": [ANNA], "not": [CLUB] })),
            with(
                keyword("dog"),
                json!({ "only": [ANNA], "not": [CLUB], "only_wins": true })
            ),
        ]),
    );
    let me = app.me();
    let here = |text| mentioned(&created(app, &saying(911, text)));
    let chat = |text| {
        let message = with(chat(912, ANNA, 7, 1), json!({ "content": text }));
        mentioned(&created(app, &message))
    };
    assert_eq!((here("bird"), chat("bird")), (vec![me], vec![]));
    assert_eq!((here("fish"), chat("fish")), (vec![], vec![me]));
    assert_eq!((here("cat"), chat("cat")), (vec![], vec![me]));
    assert_eq!((here("dog"), chat("dog")), (vec![me], vec![me]));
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

scenario!(matches_are_listed_and_stay_gone, |app| {
    known(app);
    server(app, CLUB, "Club");
    keywords(app, json!([keyword("bird")]));
    let _ = created(app, &saying(941, "first bird"));
    let _ = created(app, &saying(942, "second bird"));
    app.setting("keywordMatches").press();
    let texts = app.page().texts().join("\n");
    assert!(
        texts.contains("first bird") && texts.contains("second bird"),
        "{texts}"
    );
    app.page().dismiss();

    app.restart();
    assert!(app.stored().contains("second bird"), "a restart keeps them");
    app.setting("amountToKeep").number(1.0);
    let _ = created(app, &saying(943, "third bird"));
    app.setting("keywordMatches").press();
    let texts = app.page().texts().join("\n");
    assert!(
        texts.contains("third bird") && !texts.contains("second bird"),
        "{texts}"
    );
});

scenario!(loaded_messages_count_too, |app| {
    known(app);
    keywords(app, json!([keyword("bird")]));
    let page = json!([saying(952, "a bird"), saying(951, "nothing")]);
    let left: serde_json::Value = app.reads(Read::Messages { channel: 501 }, &page);
    assert_eq!(mentioned(&left[0]), [app.me()]);
    assert_eq!(left[1], page[1]);
    assert!(app.stored().contains("a bird"));
    assert_eq!(told(app), Vec::<String>::new());
    assert!(app.requests().is_empty(), "nothing is asked of Discord");
});

scenario!(an_unknown_account_still_hears_of_keywords, |app| {
    keywords(app, json!([keyword("bird")]));
    let message = saying(961, "a bird");
    assert_eq!(created(app, &message), message, "no mention without a name");
    assert_eq!(told(app), ["a bird"]);
});

scenario!(keywords_are_edited_in_their_window, |app| {
    known(app);
    app.setting("KeywordNotify").switch(true);
    app.setting("keywords").press();
    app.page().submit(0, "bird");
    assert_eq!(mentioned(&created(app, &saying(971, "bird"))), [app.me()]);
    app.page().submit(0, "bird|");
    assert_eq!(mentioned(&created(app, &saying(975, "hello"))), NOBODY);
    app.page().type_text(0, "(");
    let texts = app.page().texts().join("\n");
    assert!(texts.contains("doesn't read as a regex"), "{texts}");
    app.page().type_text(0, "fish");
    app.page().submit(1, &CLUB.to_string());
    let outside = with(chat(972, ANNA, 7, 1), json!({ "content": "fish" }));
    assert_eq!(created(app, &outside), outside);

    let delete = app
        .page()
        .buttons()
        .iter()
        .position(|label| *label == "Delete keyword")
        .expect("a keyword can be deleted");
    app.page().press(delete);
    assert_eq!(mentioned(&created(app, &saying(973, "fish"))), NOBODY);
    app.restart();
    assert_eq!(
        mentioned(&created(app, &saying(974, "fish"))),
        NOBODY,
        "a deleted keyword stays deleted"
    );
});
