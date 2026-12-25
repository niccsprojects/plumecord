use phoenix_runtime::{Decoration, MenuTarget, Tweak};
use plugin_harness::{App, Event, Host, Message, scenario};
use serde_json::{Value, json};

const HER: u64 = 2_000_000_000_001;
const BOT: u64 = 2_000_000_000_002;
const GUILD: u64 = 2_000_000_000_100;
const RED: u64 = 2_000_000_000_201;
const PLAIN: u64 = 2_000_000_000_202;
const GREEN: u32 = 0xFF23_A55A;
const YELLOW: u32 = 0xFFF0_B232;

fn status(app: &App, user: u64, clients: &Value) {
    app.event(
        "PRESENCE_UPDATE",
        &json!({
            "user": { "id": user.to_string() },
            "status": "online",
            "client_status": clients,
            "activities": [],
        }),
    );
}

fn person(app: &App, user: u64, bot: bool) {
    app.store(
        "users",
        &format!("{user:020}"),
        &json!({ "id": user.to_string(), "username": "her", "bot": bot }),
    );
}

fn colors(app: &App, place: Decoration, user: u64) -> Vec<u32> {
    app.decorations(place, user)
        .iter()
        .flat_map(|drawn| &drawn.pieces)
        .filter_map(|piece| piece.icons.first()?.color)
        .collect()
}

scenario!(clients_show_after_names_in_their_own_colors, |app| {
    app.setting("PlatformIndicators").switch(true);
    person(app, HER, false);
    status(app, HER, &json!({ "mobile": "idle", "desktop": "online" }));
    for place in [Decoration::MemberName, Decoration::AuthorName] {
        assert_eq!(colors(app, place, HER), [GREEN, YELLOW]);
    }

    app.setting("PlatformIndicators").switch(false);
    assert!(colors(app, Decoration::MemberName, HER).is_empty());
});

scenario!(icons_in_messages_say_what_they_are, |app| {
    app.setting("PlatformIndicators").switch(true);
    person(app, HER, false);
    status(app, HER, &json!({ "embedded": "online" }));
    colors(app, Decoration::AuthorName, HER);
    let named = |place| {
        app.decorations(place, HER)
            .iter()
            .map(|drawn| drawn.text())
            .collect::<String>()
    };
    assert_eq!(named(Decoration::AuthorName), "Console or game");
    assert_eq!(named(Decoration::MemberName), "Console or game");
});

scenario!(a_header_holds_everyones_marks, beside: ["message-logger", "message-latency"], |app| {
    const SENT: u64 = 100_000_000_000 << 22;
    const LATE: u64 = 4_000 << 22;
    app.setting("PlatformIndicators").switch(true);
    app.setting_of("message-logger", "MessageLogger").switch(true);
    person(app, HER, false);
    status(app, HER, &json!({ "desktop": "online" }));
    let id = SENT + LATE;
    let message = Message::new(id).by(HER).nonce(SENT).saying("see you");
    let says = |place, of| {
        app.decorations(place, of)
            .iter()
            .map(|drawn| drawn.text())
            .collect::<String>()
    };
    let marked = |app| {
        colors(app, Decoration::AuthorName, HER);
        assert_eq!(colors(app, Decoration::AuthorName, HER), [GREEN]);
        if matches!(app.host(), Host::Windows | Host::Linux) {
            assert_eq!(
                says(Decoration::MessageHeaderStart, id),
                "This message was sent with a delay of 4 seconds."
            );
        }
    };

    app.gateway(Event::MessageCreate, &message);
    marked(app);
    assert_eq!(says(Decoration::MessageTime, id), "");

    assert!(app.receive(Event::MessageDelete, &message).is_none());
    marked(app);
    assert!(says(Decoration::MessageTime, id).starts_with("deleted "));
});

scenario!(another_account_signing_in_again_forgets_nobody, |app| {
    app.setting("PlatformIndicators").switch(true);
    person(app, HER, false);
    status(app, HER, &json!({ "desktop": "online" }));
    colors(app, Decoration::MemberName, HER);
    for session in ["first", "second"] {
        app.event(
            "READY",
            &json!({ "user": { "id": "2000000000003" }, "session_id": session, "sessions": [] }),
        );
        assert_eq!(colors(app, Decoration::MemberName, HER), [GREEN]);
    }
});

scenario!(bots_show_nothing, |app| {
    app.setting("PlatformIndicators").switch(true);
    person(app, BOT, true);
    status(app, BOT, &json!({ "web": "online" }));
    assert!(colors(app, Decoration::MemberName, BOT).is_empty());
});

scenario!(bots_show_once_they_are_asked_for, |app| {
    app.setting("PlatformIndicators").switch(true);
    person(app, BOT, true);
    status(app, BOT, &json!({ "web": "online" }));
    assert!(colors(app, Decoration::MemberName, BOT).is_empty());

    app.setting("showBots").switch(true);
    for place in [Decoration::MemberName, Decoration::AuthorName] {
        assert_eq!(colors(app, place, BOT), [GREEN]);
    }

    app.setting("showBots").switch(false);
    assert!(colors(app, Decoration::MemberName, BOT).is_empty());
});

scenario!(the_member_list_brings_statuses, |app| {
    app.setting("PlatformIndicators").switch(true);
    app.event(
        "GUILD_MEMBER_LIST_UPDATE",
        &json!({
            "guild_id": GUILD.to_string(),
            "id": "everyone",
            "ops": [{ "op": "SYNC", "range": [0, 99], "items": [
                { "group": { "id": "online", "count": 2 } },
                { "member": {
                    "user": { "id": HER.to_string() },
                    "presence": { "client_status": { "web": "online" } },
                } },
                { "member": {
                    "user": { "id": BOT.to_string(), "bot": true },
                    "presence": { "client_status": { "web": "online" } },
                } },
            ] }],
        }),
    );
    assert_eq!(colors(app, Decoration::MemberName, HER), [GREEN]);
    assert!(colors(app, Decoration::MemberName, BOT).is_empty());
});

scenario!(each_place_has_its_own_switch, |app| {
    app.setting("PlatformIndicators").switch(true);
    app.setting("messages").switch(false);
    person(app, HER, false);
    status(app, HER, &json!({ "desktop": "online" }));
    colors(app, Decoration::MemberName, HER);
    assert_eq!(colors(app, Decoration::MemberName, HER), [GREEN]);
    assert!(colors(app, Decoration::AuthorName, HER).is_empty());
});

scenario!(marks_beside_names_are_held_only_while_on, |app| {
    for (toggle, tweak) in [
        ("ForceOwnerCrown", Tweak::ForceOwnerCrown),
        ("ColorSighted", Tweak::RoundStatusDots),
        ("MentionAvatars", Tweak::MentionAvatars),
        ("MoreUserTags", Tweak::UserTags),
    ] {
        app.setting(toggle).switch(true);
        assert_eq!(app.tweaks(), [tweak]);
        app.setting(toggle).switch(false);
        assert_eq!(app.tweaks(), []);
    }
});

scenario!(phones_on_avatars_follow_their_setting, |app| {
    app.setting("PlatformIndicators").switch(true);
    assert_eq!(app.tweaks(), [Tweak::PhoneStatusDots], "on at first");
    app.setting("colorMobileIndicator").switch(false);
    assert_eq!(app.tweaks(), []);
    app.setting("colorMobileIndicator").switch(true);
    assert_eq!(app.tweaks(), [Tweak::PhoneStatusDots]);
    app.setting("PlatformIndicators").switch(false);
    assert_eq!(app.tweaks(), [], "gone with the icons");
});

scenario!(the_at_goes_only_while_mentions_have_pictures, |app| {
    app.setting("showAtSymbol").switch(false);
    assert_eq!(app.tweaks(), []);
    app.setting("MentionAvatars").switch(true);
    assert_eq!(app.tweaks(), [Tweak::MentionAvatars, Tweak::MentionNoAt]);
    app.setting("showAtSymbol").switch(true);
    assert_eq!(app.tweaks(), [Tweak::MentionAvatars]);
});

scenario!(the_typing_line_follows_its_settings, |app| {
    app.setting("amITyping").switch(true);
    assert_eq!(app.tweaks(), []);
    app.setting("TypingTweaks").switch(true);
    assert_eq!(
        app.tweaks(),
        [
            Tweak::TypingAvatars,
            Tweak::TypingMyself,
            Tweak::TypingNames,
            Tweak::TypingOthers,
            Tweak::TypingRoleColors,
        ]
    );
    for key in ["amITyping", "showAvatars", "showRoleColors", "alternativeFormatting"] {
        app.setting(key).switch(false);
    }
    assert_eq!(app.tweaks(), [Tweak::TypingNames]);
    app.setting("showAvatars").switch(true);
    assert_eq!(app.tweaks(), [Tweak::TypingAvatars, Tweak::TypingNames]);
    app.setting("TypingTweaks").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(the_account_itself_stays_out_of_the_typing_line_at_first, |app| {
    app.setting("TypingTweaks").switch(true);
    assert!(!app.tweaks().contains(&Tweak::TypingMyself));
});

scenario!(a_role_gives_its_color_and_icon, |app| {
    app.store(
        "guilds",
        &format!("{GUILD:020}"),
        &json!({ "roles": [
            { "id": RED.to_string(), "color": 0x00E9_1E63, "icon": "abc" },
            { "id": PLAIN.to_string(), "color": 0, "icon": null },
        ] }),
    );
    app.setting("BetterRoleContext").switch(true);
    let color = app.menu_row(MenuTarget::User, "Copy Role Color");
    assert!(color.shown_on(RED));
    assert!(!color.shown_on(PLAIN));
    color.press(RED);
    assert_eq!(app.copied(), ["#e91e63"]);

    app.event(
        "GUILD_ROLE_UPDATE",
        &json!({
            "guild_id": GUILD.to_string(),
            "role": { "id": RED.to_string(), "color": 0, "icon": null },
        }),
    );
    assert!(
        !app.menu_row(MenuTarget::User, "View Role Icon")
            .shown_on(RED)
    );
});

scenario!(a_role_lists_who_has_it, |app| {
    app.store(
        "guilds",
        &format!("{GUILD:020}"),
        &json!({ "roles": [{ "id": RED.to_string(), "name": "Red", "color": 0, "icon": null }] }),
    );
    for (user, name, roles) in [
        (HER, "Hera", vec![PLAIN.to_string(), RED.to_string()]),
        (BOT, "Botty", vec![PLAIN.to_string()]),
    ] {
        app.store(
            "users",
            &format!("{user:020}"),
            &json!({ "id": user.to_string(), "username": name.to_lowercase(), "global_name": name, "avatar": "abc" }),
        );
        app.store(
            "members",
            &format!("{GUILD:020}:{user:020}"),
            &json!({ "user_id": user.to_string(), "nick": null, "roles": roles }),
        );
    }
    app.setting("BetterRoleContext").switch(true);
    app.menu_row(MenuTarget::User, "View Role Members")
        .press(RED);

    assert_eq!(app.page().title(), "Red");
    assert_eq!(app.page().texts(), ["Hera", "hera"]);
    assert_eq!(app.requests(), []);
    app.page().press_part(0);
    assert!(!app.page_open());
    assert_eq!(app.opened(), [format!("https://discord.com/users/{HER}")]);

    app.menu_row(MenuTarget::User, "View Role Members")
        .press(RED);
    app.setting("BetterRoleContext").switch(false);
    assert!(!app.page_open());
});

const CHANNEL: u64 = 2_000_000_000_301;
const OTHER_CHANNEL: u64 = 2_000_000_000_302;
const THREAD: u64 = 2_000_000_000_303;
const BOSS: u64 = 2_000_000_000_010;
const MANAGE_MESSAGES: u64 = 1 << 13;

fn role(id: u64, permissions: u64) -> Value {
    json!({ "id": id.to_string(), "permissions": permissions.to_string() })
}

fn channel(app: &App, id: u64, kind: u8, parent: Option<u64>, overwrites: &Value) {
    app.store(
        "channels",
        &format!("{GUILD:020}:{id:020}"),
        &json!({
            "id": id.to_string(),
            "type": kind,
            "parent_id": parent.map(|id| id.to_string()),
            "permission_overwrites": overwrites,
        }),
    );
}

fn member(app: &App, user: u64, roles: &[u64]) {
    app.store(
        "members",
        &format!("{GUILD:020}:{user:020}"),
        &json!({
            "user_id": user.to_string(),
            "roles": roles.iter().map(u64::to_string).collect::<Vec<_>>(),
        }),
    );
}

fn tagged(app: &App, permissions: u64) {
    app.store(
        "guilds",
        &format!("{GUILD:020}"),
        &json!({
            "properties": { "owner_id": BOSS.to_string() },
            "roles": [role(GUILD, 0), role(RED, permissions)],
        }),
    );
    for id in [CHANNEL, OTHER_CHANNEL] {
        channel(app, id, 0, None, &json!([]));
    }
    person(app, HER, false);
    member(app, HER, &[RED]);
    app.setting("MoreUserTags").switch(true);
}

fn write(app: &App, id: u64, by: u64, channel: u64) {
    app.gateway(
        Event::MessageCreate,
        &Message::new(id).by(by).in_channel(channel).saying("hi"),
    );
}

fn tag_and_reason(app: &App, place: Decoration, id: u64) -> Vec<String> {
    app.decorations(place, id)
        .iter()
        .flat_map(|drawn| &drawn.pieces)
        .filter(|piece| {
            piece
                .icons
                .iter()
                .any(|icon| icon.uri.as_deref() == Some("sunbird:tag"))
        })
        .map(|piece| piece.text.clone())
        .collect()
}

fn tag(app: &App, place: Decoration, id: u64) -> String {
    let mut drawn = tag_and_reason(app, place, id);
    assert_ne!(drawn.len(), 1, "every tag says why it is there");
    if drawn.is_empty() {
        String::new()
    } else {
        drawn.remove(0)
    }
}

scenario!(the_first_permission_that_fits_names_the_tag, |app| {
    tagged(app, 0);
    write(app, 1_001, HER, CHANNEL);
    write(app, 1_002, BOSS, CHANNEL);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_002), "OWNER");
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "");
    for (permissions, text) in [
        (1 << 40, "CHAT MOD"),
        (1 << 40 | 1 << 22, "VC MOD"),
        (1 << 22 | MANAGE_MESSAGES, "MOD"),
        (MANAGE_MESSAGES | 1 << 5, "STAFF"),
        (1 << 3, "ADMIN"),
        (0, ""),
    ] {
        app.event(
            "GUILD_ROLE_UPDATE",
            &json!({ "guild_id": GUILD.to_string(), "role": role(RED, permissions) }),
        );
        assert_eq!(tag(app, Decoration::MessageHeader, 1_001), text);
    }
});

scenario!(the_rules_of_a_channel_count, |app| {
    tagged(app, MANAGE_MESSAGES);
    let quiet = json!([{
        "id": RED.to_string(), "type": 0, "allow": "0", "deny": MANAGE_MESSAGES.to_string(),
    }]);
    channel(app, OTHER_CHANNEL, 0, None, &quiet);
    channel(app, THREAD, 11, Some(OTHER_CHANNEL), &Value::Null);
    for (id, channel, text) in [
        (1_001, CHANNEL, "MOD"),
        (1_002, OTHER_CHANNEL, ""),
        (1_003, THREAD, ""),
    ] {
        write(app, id, HER, channel);
        assert_eq!(tag(app, Decoration::MessageHeader, id), text);
    }
    let before = [1_001, 1_002, 1_003].map(|id| app.redrawn(id));
    app.event(
        "CHANNEL_UPDATE",
        &json!({
            "id": OTHER_CHANNEL.to_string(),
            "guild_id": GUILD.to_string(),
            "permission_overwrites": [],
        }),
    );
    let after = [1_001, 1_002, 1_003].map(|id| app.redrawn(id));
    assert_eq!(after, [before[0], before[1] + 1, before[2] + 1]);
    for id in [1_002, 1_003] {
        assert_eq!(tag(app, Decoration::MessageHeader, id), "MOD");
    }
});

scenario!(a_new_role_or_owner_changes_the_tag, |app| {
    tagged(app, MANAGE_MESSAGES);
    write(app, 1_001, HER, CHANNEL);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "MOD");
    let roles = |roles: &[u64]| {
        json!({
            "guild_id": GUILD.to_string(),
            "user": { "id": HER.to_string(), "username": "her" },
            "roles": roles.iter().map(u64::to_string).collect::<Vec<_>>(),
        })
    };
    app.event("GUILD_MEMBER_UPDATE", &roles(&[]));
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "");
    app.event("GUILD_MEMBER_UPDATE", &roles(&[RED]));
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "MOD");
    app.event(
        "GUILD_UPDATE",
        &json!({ "id": GUILD.to_string(), "owner_id": HER.to_string() }),
    );
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "OWNER");
});

scenario!(an_owner_without_the_owner_tag_gets_no_other, |app| {
    tagged(app, 0);
    write(app, 1_001, BOSS, CHANNEL);
    app.setting("ownerInChat").switch(false);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "");
    app.setting("ownerInChat").switch(true);
    app.setting("ownerText").text("Boss");
    assert_eq!(
        tag_and_reason(app, Decoration::MessageHeader, 1_001),
        ["BOSS", "Owns the server"]
    );
    app.setting("ownerText").text(" ");
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "OWNER");
});

scenario!(a_hidden_tag_makes_room_for_the_next, |app| {
    tagged(app, MANAGE_MESSAGES | 1 << 22);
    write(app, 1_001, HER, CHANNEL);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "MOD");
    app.setting("modInChat").switch(false);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "VC MOD");
    app.setting("MoreUserTags").switch(false);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "");
});

scenario!(webhooks_and_bots_have_their_own_rules, |app| {
    tagged(app, MANAGE_MESSAGES);
    member(app, BOT, &[RED]);
    person(app, BOT, true);
    let message = |id: u64, extra: Value| {
        let mut json = json!({
            "id": id.to_string(),
            "channel_id": CHANNEL.to_string(),
            "guild_id": GUILD.to_string(),
            "type": 0,
            "content": "news",
            "timestamp": "2026-12-22T10:00:00.000000+00:00",
            "webhook_id": "77",
            "author": { "id": "77", "username": "News", "discriminator": "0000", "bot": true },
        });
        json.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        app.event("MESSAGE_CREATE", &json);
    };
    message(1_001, json!({}));
    message(
        1_002,
        json!({ "message_reference": { "channel_id": "5", "message_id": "6" } }),
    );
    message(
        1_003,
        json!({ "author": {
            "id": BOT.to_string(), "username": "Botty", "discriminator": "1234", "bot": true,
        } }),
    );
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "WEBHOOK");
    assert_eq!(tag(app, Decoration::MessageHeader, 1_002), "");
    assert_eq!(tag(app, Decoration::MessageHeader, 1_003), "MOD");

    app.setting("showWebhookTagFully").switch(true);
    app.setting("dontShowForBots").switch(true);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "WEBHOOK");
    assert_eq!(tag(app, Decoration::MessageHeader, 1_002), "WEBHOOK");
    assert_eq!(tag(app, Decoration::MessageHeader, 1_003), "");
});

scenario!(bot_stands_for_app_only_while_asked_for, |app| {
    app.setting("noAppsAllowed").switch(true);
    assert_eq!(app.tweaks(), []);
    app.setting("MoreUserTags").switch(true);
    assert_eq!(app.tweaks(), [Tweak::BotTag, Tweak::UserTags]);
    app.setting("noAppsAllowed").switch(false);
    app.setting("dontShowBotTag").switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoAppTag, Tweak::UserTags]);
    app.setting("dontShowBotTag").switch(false);
    assert_eq!(app.tweaks(), [Tweak::UserTags]);
});

scenario!(a_place_without_a_message_box_shows_no_tags_of_the_last_server, |app| {
    let (first, second) = (app.server(), app.server());
    let (chat, forum) = (first.channel().open(), second.channel());
    for (server, channel, owner, kind) in [
        (first.id(), chat.id(), HER, 0),
        (second.id(), forum.id(), BOSS, 15),
    ] {
        app.store(
            "guilds",
            &format!("{server:020}"),
            &json!({
                "properties": { "owner_id": owner.to_string() },
                "roles": [
                    { "id": server.to_string(), "permissions": "0" },
                    role(RED, MANAGE_MESSAGES),
                ],
            }),
        );
        app.store(
            "channels",
            &format!("{server:020}:{channel:020}"),
            &json!({ "id": channel.to_string(), "type": kind, "permission_overwrites": [] }),
        );
        app.store(
            "members",
            &format!("{server:020}:{HER:020}"),
            &json!({ "user_id": HER.to_string(), "roles": [RED.to_string()] }),
        );
    }
    app.setting("MoreUserTags").switch(true);
    let places = [Decoration::MemberName, Decoration::ProfileName];
    for place in places {
        assert_eq!(tag(app, place, HER), "OWNER");
    }
    let _ = forum.open_without_box();
    for place in places {
        assert_eq!(tag(app, place, HER), "MOD");
        assert_eq!(tag(app, place, BOSS), "OWNER");
    }
    app.open_no_channel();
    for place in places {
        assert_eq!(tag(app, place, HER), "");
        assert_eq!(tag(app, place, BOSS), "");
    }
    write(app, 1_001, HER, chat.id());
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "OWNER");
});

scenario!(lists_and_profiles_follow_the_open_channel, |app| {
    let server = app.server();
    let (here, there) = (server.channel().open(), server.channel());
    app.store(
        "guilds",
        &format!("{:020}", server.id()),
        &json!({
            "properties": { "owner_id": BOSS.to_string() },
            "roles": [
                { "id": server.id().to_string(), "permissions": "0" },
                role(RED, MANAGE_MESSAGES),
            ],
        }),
    );
    let place = |channel: u64, overwrites: Value| {
        app.store(
            "channels",
            &format!("{:020}:{channel:020}", server.id()),
            &json!({
                "id": channel.to_string(), "type": 0, "permission_overwrites": overwrites,
            }),
        );
    };
    place(here.id(), json!([]));
    place(
        there.id(),
        json!([{
            "id": HER.to_string(), "type": 1, "allow": "0", "deny": MANAGE_MESSAGES.to_string(),
        }]),
    );
    app.store(
        "members",
        &format!("{:020}:{HER:020}", server.id()),
        &json!({ "user_id": HER.to_string(), "roles": [RED.to_string()] }),
    );
    app.setting("MoreUserTags").switch(true);
    for place in [Decoration::MemberName, Decoration::ProfileName] {
        assert_eq!(tag(app, place, HER), "MOD");
        assert_eq!(tag(app, place, BOSS), "OWNER");
    }
    let there = there.open();
    assert_eq!(tag(app, Decoration::MemberName, HER), "");
    app.setting("ownerInLists").switch(false);
    assert_eq!(tag(app, Decoration::MemberName, BOSS), "");
    write(app, 1_001, BOSS, there.id());
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "OWNER");
});
