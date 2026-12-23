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
        colors(app, place, HER);
        assert_eq!(colors(app, place, HER), [GREEN, YELLOW]);
    }

    status(app, HER, &json!({}));
    assert!(colors(app, Decoration::MemberName, HER).is_empty());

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
    assert_eq!(named(Decoration::AuthorName), "Embedded (Console or Game)");
    assert_eq!(named(Decoration::MemberName), "Embedded (Console or Game)");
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

scenario!(bots_and_strangers_show_nothing, |app| {
    app.setting("PlatformIndicators").switch(true);
    person(app, BOT, true);
    status(app, BOT, &json!({ "web": "online" }));
    for user in [BOT, HER] {
        colors(app, Decoration::MemberName, user);
        assert!(colors(app, Decoration::MemberName, user).is_empty());
    }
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
    ] {
        app.setting(toggle).switch(true);
        assert_eq!(app.tweaks(), [tweak]);
        app.setting(toggle).switch(false);
        assert_eq!(app.tweaks(), []);
    }
});

scenario!(the_at_goes_only_while_mentions_have_pictures, |app| {
    app.setting("showAtSymbol").switch(false);
    assert_eq!(app.tweaks(), []);
    app.setting("MentionAvatars").switch(true);
    assert_eq!(app.tweaks(), [Tweak::MentionAvatars, Tweak::MentionNoAt]);
    app.setting("showAtSymbol").switch(true);
    assert_eq!(app.tweaks(), [Tweak::MentionAvatars]);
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
