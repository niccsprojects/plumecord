use std::time::Duration;

use phoenix_runtime::{Chosen, Tweak};
use plugin_harness::{App, scenario};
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
    assert_eq!(told(app), ["You lost Crew in Club"]);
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
