use phoenix_runtime::{Decoration, MenuTarget, Tweak};
use plugin_harness::{App, Event, Message, scenario};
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
    assert_eq!(colors(app, Decoration::MemberName, HER), [GREEN, YELLOW]);

    app.setting("PlatformIndicators").switch(false);
    assert!(colors(app, Decoration::MemberName, HER).is_empty());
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

scenario!(tags_switched_off_leave_nothing_behind, |app| {
    tagged(app, 1 << 3);
    write(app, 1_001, HER, CHANNEL);
    assert_eq!(tag(app, Decoration::MessageHeader, 1_001), "ADMIN");

    app.setting("MoreUserTags").switch(false);
    for (place, id) in [
        (Decoration::MessageHeader, 1_001),
        (Decoration::MemberName, HER),
        (Decoration::ProfileName, HER),
    ] {
        assert!(app.decorations(place, id).is_empty(), "{place:?}");
    }
    assert!(app.draws_anew_last());
});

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

fn restart_with(app: &App, key: &str, text: &str) {
    let mut stored = serde_json::from_str(&app.stored()).unwrap_or_else(|_| json!({}));
    stored[key] = json!(text);
    app.restart_storing(&stored.to_string());
}

#[cfg(windows)]
scenario!(unreadable_time_zones_are_left_alone, |app| {
    person(app, HER, false);
    app.setting("Timezones").switch(true);
    restart_with(app, "timeZones", "{\"1\":\"Asia/Tokyo\"");
    app.menu_row(MenuTarget::User, "Time Zone").press(HER);
    assert!(!app.page_open());
    assert_eq!(
        app.toasts().last().map(String::as_str),
        Some("Your saved time zones can't be read, so nothing was changed")
    );
    assert!(app.stored().contains("Asia/Tokyo\\\"\""));
});

scenario!(unreadable_colors_are_left_alone, |app| {
    person(app, HER, false);
    app.setting("IrcColors").switch(true);
    restart_with(app, "nameColors", "{\"1\":\"#123456\"");
    app.menu_row(MenuTarget::User, "Name Color").press(HER);
    assert!(!app.page_open());
    assert_eq!(
        app.toasts().last().map(String::as_str),
        Some("Your saved colors can't be read, so nothing was changed")
    );
    assert!(app.stored().contains("123456\\\"\""));
});
