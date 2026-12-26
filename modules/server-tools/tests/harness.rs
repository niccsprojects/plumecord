use std::time::Duration;

use phoenix_runtime::{Decoration, MenuTarget};
use plugin_harness::{App, scenario};
use serde_json::{Value, json};

const FRIEND: u64 = 5_000_000_000_000_001;
const BLOCKED: u64 = 5_000_000_000_000_002;
const IGNORED: u64 = 5_000_000_000_000_003;
const STRANGER: u64 = 5_000_000_000_000_004;
const FAR_FRIEND: u64 = 5_000_000_000_000_005;
const NOON: u64 = 1_767_268_800_000;
const PAUSED: &str = "Invites paused for this server";

fn key(id: u64) -> String {
    format!("{id:020}")
}

fn guild(id: u64, owner: u64, features: &[&str]) -> Value {
    json!({
        "properties": {
            "id": id.to_string(),
            "name": "Birds",
            "description": "All about birds",
            "icon": "abc",
            "banner": "def",
            "owner_id": owner.to_string(),
            "features": features,
            "preferred_locale": "en-US",
            "verification_level": 2,
            "vanity_url_code": null,
            "premium_subscription_count": 7,
            "premium_tier": 2,
        },
        "roles": [
            { "id": id.to_string(), "permissions": "1024" },
            { "id": "77", "permissions": "32" },
        ],
        "member_count": 1234,
        "joined_at_ms": NOON,
    })
}

fn person(app: &App, server: u64, id: u64, name: &str, relationship: &Value) {
    app.store(
        "users",
        &key(id),
        &json!({
            "id": id.to_string(), "username": name.to_lowercase(), "global_name": name,
            "discriminator": "0", "avatar": null, "bot": false, "system": false,
        }),
    );
    if server != 0 {
        app.store(
            "members",
            &format!("{server:020}:{id:020}"),
            &json!({ "user_id": id.to_string(), "nick": null, "roles": [] }),
        );
    }
    if !relationship.is_null() {
        app.store("relationships", &key(id), relationship);
    }
}

fn birds(app: &App) -> u64 {
    let server = app.server().id();
    app.store("guilds", &key(server), &guild(server, STRANGER, &[]));
    person(app, server, STRANGER, "Olive", &Value::Null);
    person(
        app,
        server,
        FRIEND,
        "Finn",
        &json!({ "id": FRIEND.to_string(), "type": 1 }),
    );
    person(
        app,
        server,
        BLOCKED,
        "Bo",
        &json!({ "id": BLOCKED.to_string(), "type": 2 }),
    );
    person(
        app,
        server,
        IGNORED,
        "Ines",
        &json!({ "id": IGNORED.to_string(), "type": 0, "user_ignored": true }),
    );
    person(
        app,
        0,
        FAR_FRIEND,
        "Faye",
        &json!({ "id": FAR_FRIEND.to_string(), "type": 1 }),
    );
    server
}

fn shown(app: &App) -> Vec<String> {
    app.page().texts().iter().map(ToString::to_string).collect()
}

fn tooltip(app: &App, server: u64) -> Vec<String> {
    app.decorations(Decoration::ServerTooltip, server)
        .into_iter()
        .flat_map(|drawn| drawn.pieces)
        .map(|piece| piece.text)
        .filter(|text| !text.is_empty())
        .collect()
}

scenario!(server_info_lists_the_facts, |app| {
    app.setting("ServerInfo").switch(true);
    let server = birds(app);
    app.menu_row(MenuTarget::Guild, "Server Info").press(server);

    assert_eq!(app.page().title(), "Server Info");
    let texts = shown(app);
    for pair in [
        ["Server Owner", "Olive (olive)"],
        ["Joined At", "Jan 1, 2026"],
        ["Vanity Link", "-"],
        ["Preferred Locale", "en-US"],
        ["Verification Level", "Medium"],
        ["Server Boosts", "7 (Level 2)"],
        ["Roles", "1"],
    ] {
        assert!(
            texts.windows(2).any(|two| two == pair),
            "{pair:?} in {texts:?}"
        );
    }
    let cdn = "https://cdn.discordapp.com";
    assert_eq!(
        app.page().images(),
        [
            format!("{cdn}/icons/{server}/abc.webp?size=160"),
            format!("{cdn}/banners/{server}/def.webp?size=1024"),
            format!("{cdn}/embed/avatars/{}.png", (STRANGER >> 22) % 6),
        ]
    );
    assert_eq!(app.requests(), []);
});

scenario!(paused_invites_show_to_members, |app| {
    let server = app.server().id();
    app.store(
        "guilds",
        &key(server),
        &guild(server, STRANGER, &["INVITES_DISABLED"]),
    );
    let open = app.server().id();
    app.store("guilds", &key(open), &guild(open, STRANGER, &["COMMUNITY"]));
    app.setting("ShowHiddenThings").switch(true);

    assert_eq!(tooltip(app, server), [PAUSED]);
    assert!(tooltip(app, open).is_empty());
    assert_eq!(app.requests(), []);

    app.event(
        "GUILD_UPDATE",
        &json!({ "id": server.to_string(), "features": [] }),
    );
    app.event(
        "GUILD_UPDATE",
        &json!({ "id": open.to_string(), "features": ["INVITES_DISABLED"] }),
    );
    app.elapse(Duration::from_millis(1));
    assert!(tooltip(app, server).is_empty());
    assert_eq!(tooltip(app, open), [PAUSED]);

    app.setting("ShowHiddenThings").switch(false);
    assert!(tooltip(app, open).is_empty());
});

scenario!(tabs_list_people_in_the_server, |app| {
    app.setting("ServerInfo").switch(true);
    let server = birds(app);
    app.menu_row(MenuTarget::Guild, "Server Info").press(server);
    for (tab, name, username) in [
        ("friends", "Finn", "finn"),
        ("blocked", "Bo", "bo"),
        ("ignored", "Ines", "ines"),
    ] {
        app.page().pick(tab);
        assert_eq!(
            shown(app),
            [
                "Birds",
                "All about birds",
                "Only people Discord has loaded on this PC",
                name,
                username
            ]
        );
    }
    app.page().pick("server");
    assert!(shown(app).contains(&"Server Owner".to_owned()));
    let both = json!({ "id": FRIEND.to_string(), "type": 1, "user_ignored": true });
    person(app, server, FRIEND, "Finn", &both);
    app.menu_row(MenuTarget::Guild, "Server Info").press(server);
    for tab in ["friends", "ignored"] {
        app.page().pick(tab);
        assert!(shown(app).contains(&"Finn".to_owned()), "{tab}");
    }
    assert_eq!(app.requests(), []);
});

scenario!(a_click_on_a_hidden_channel_sends_nothing, |app| {
    let server = app.server().id();
    app.setting("ShowHiddenChannels").switch(true);
    let row = app.menu_row(MenuTarget::Channel, "No Access");
    let types = [(0, "text"), (15, "forum"), (2, "voice"), (13, "stage")];
    for (id, (of, kind)) in (6_000_000_000_000_000_001_u64..).zip(types) {
        app.store(
            "channels",
            &format!("{}:{}", key(server), key(id)),
            &json!({ "id": id.to_string(), "type": of, "name": "x", "flags": 131_072 }),
        );
        row.press(id);
        assert_eq!(
            app.page().title(),
            format!(
                "Hidden {kind} channel\nNo Access\nYou don't have access, so Discord hides its name and contents."
            )
        );
        assert!(!shown(app).contains(&"x".to_owned()));
    }
    assert_eq!(app.requests(), []);
});
