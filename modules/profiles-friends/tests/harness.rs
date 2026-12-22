use std::time::Duration;

use phoenix_runtime::{Hints, MenuTarget};
use plugin_harness::{Api, App, Change, scenario};
use serde_json::{Value, json};

const API: &str = "https://manti.vendicated.dev/api/reviewdb";

fn review(id: u64, author: u64, name: &str, comment: &str) -> Value {
    json!({
        "id": id,
        "sender": {
            "discordID": author.to_string(),
            "username": name,
            "profilePhoto": format!("https://cdn.discordapp.com/avatars/{author}/a.png"),
            "badges": [],
        },
        "comment": comment,
        "type": 0,
        "score": 1,
        "timestamp": 1_767_225_600,
    })
}

fn answer(app: &App, target: u64, reviews: &[Value]) {
    app.web(
        &format!("{API}/users/{target}/reviews"),
        200,
        &json!({
            "success": true,
            "reviews": reviews,
            "reviewCount": reviews.len(),
            "hasNextPage": false,
        }),
    );
}

fn button(app: &App, label: &str) -> usize {
    let page = app.page();
    page.buttons()
        .iter()
        .position(|shown| *shown == label)
        .unwrap_or_else(|| panic!("no {label:?} among {:?}", page.buttons()))
}

fn only_reviewdb(app: &App) {
    let fetched = app.fetched();
    assert!(
        fetched.iter().all(|sent| sent.url.starts_with(API)),
        "{fetched:?}"
    );
}

scenario!(profile_page_lists_reviews, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let author = app.user();
    answer(
        app,
        person.id(),
        &[review(7, author.id(), "alice", "Kind and helpful")],
    );

    app.profile_tab("Reviews").open(person);

    let page = app.page();
    assert_eq!(page.title(), "Reviews");
    assert_eq!(
        page.texts(),
        ["1 review", "alice", "1 Jan 2026", "·", "1", "Kind and helpful"]
    );
    assert_eq!(
        page.images(),
        [format!(
            "https://cdn.discordapp.com/avatars/{}/a.png",
            author.id()
        )]
    );
    assert_eq!(page.buttons(), ["Log in to ReviewDB with Discord"]);
    let fetched = app.fetched();
    assert!(fetched.iter().all(|sent| sent.method == "GET"));
    assert!(fetched.iter().any(|sent| {
        sent.url == format!("{API}/users/{}/reviews?flags=0&offset=0", person.id())
    }));
    only_reviewdb(app);
});

scenario!(system_warning_is_a_notice_and_no_review, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let mut warning = review(0, 0, "Warning", "Be respectful to other users");
    warning["type"] = json!(3);
    answer(app, person.id(), &[warning]);

    app.profile_tab("Reviews").open(person);

    let page = app.page();
    assert_eq!(
        page.texts(),
        ["Be respectful to other users", "No reviews yet"]
    );
    assert!(page.images().is_empty());
    assert_eq!(page.hinted(Hints::CENTER), 1);
    assert_eq!(page.hinted(Hints::LIST), 1);
    assert_eq!(page.hinted(Hints::TEXT_SM), 2);
    assert_eq!(page.buttons(), ["Log in to ReviewDB with Discord"]);
});

scenario!(person_menu_opens_their_reviews, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let author = app.user();
    answer(
        app,
        person.id(),
        &[review(9, author.id(), "bob", "Always helpful")],
    );

    app.menu_row(MenuTarget::User, "View Reviews")
        .press(person.id());

    let page = app.page();
    assert_eq!(page.title(), "Reviews");
    assert!(page.texts().contains(&"Always helpful"));
    assert!(app.fetched().iter().any(|sent| {
        sent.url
            .starts_with(&format!("{API}/users/{}/reviews?", person.id()))
    }));
    only_reviewdb(app);
});

scenario!(server_menu_opens_server_reviews, |app| {
    app.setting("ReviewDB").switch(true);
    let server = app.server();
    let author = app.user();
    answer(
        app,
        server.id(),
        &[review(8, author.id(), "bob", "Friendly server")],
    );

    app.menu_row(MenuTarget::Guild, "View Reviews")
        .press(server.id());

    let page = app.page();
    assert_eq!(page.title(), "Server reviews");
    assert!(page.texts().contains(&"Friendly server"));
    assert!(app.fetched().iter().any(|sent| {
        sent.url
            .starts_with(&format!("{API}/users/{}/reviews?", server.id()))
    }));
    only_reviewdb(app);
});

scenario!(blocked_authors_are_hidden_by_default, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let rude = app.user();
    let kind = app.user();
    rude.block();
    answer(
        app,
        person.id(),
        &[
            review(1, rude.id(), "rude", "Rude words"),
            review(2, kind.id(), "kind", "Nice words"),
        ],
    );

    app.profile_tab("Reviews").open(person);

    let texts = app.page().texts().join("\n");
    assert!(texts.contains("Nice words"));
    assert!(!texts.contains("Rude words"));

    app.setting("hideBlockedUsers").switch(false);

    assert!(app.page().texts().contains(&"Rude words"));
});

scenario!(blocked_people_come_from_discords_own_cache, |app| {
    app.reply(Api::Relationships, 500);
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let rude = app.user();
    let later = app.user();
    rude.block();
    answer(
        app,
        person.id(),
        &[
            review(1, rude.id(), "rude", "Rude words"),
            review(2, later.id(), "later", "Later words"),
        ],
    );
    let shown = |words: &str| {
        app.profile_tab("Reviews").open(person);
        app.page().texts().contains(&words)
    };
    assert!(!shown("Rude words"));
    assert!(shown("Later words"));

    app.change(Change::Blocked { user: later.id() });
    app.change(Change::Forgiven { user: rude.id() });
    assert!(shown("Rude words"));
    assert!(!shown("Later words"));
    assert_eq!(app.requests(), [], "Discord is never asked");
});

scenario!(nothing_is_fetched_while_the_toggle_is_off, |app| {
    let person = app.user();
    let server = app.server();
    answer(app, person.id(), &[]);
    answer(app, server.id(), &[]);
    app.approve_authorization();
    app.web(
        &format!("{API}/auth"),
        200,
        &json!({ "success": true, "token": "reviewdb-token" }),
    );

    assert!(app.tabs().is_empty());
    assert!(!app.has_menu_row(MenuTarget::Guild, "View Reviews"));
    phoenix_runtime::press("profiles-friends", "login");
    phoenix_runtime::press("profiles-friends", "blocks");
    app.elapse(Duration::ZERO);

    app.setting("ReviewDB").switch(true);
    assert_eq!(app.tabs(), ["Reviews"]);
    app.setting("ReviewDB").switch(false);

    assert!(app.tabs().is_empty());
    assert!(!app.has_menu_row(MenuTarget::Guild, "View Reviews"));
    assert!(app.fetched().is_empty(), "{:?}", app.fetched());
    assert!(app.requests().is_empty());
});

scenario!(no_review_is_posted_without_a_press, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let author = app.user();
    answer(
        app,
        person.id(),
        &[review(5, author.id(), "carol", "Fair trader")],
    );
    app.approve_authorization();
    app.web(
        &format!("{API}/auth"),
        200,
        &json!({ "success": true, "token": "reviewdb-token" }),
    );

    app.profile_tab("Reviews").open(person);
    assert!(
        app.fetched()
            .iter()
            .all(|sent| !sent.url.starts_with(&format!("{API}/auth")))
    );

    app.page()
        .press(button(app, "Log in to ReviewDB with Discord"));
    let page = app.page();
    assert_eq!(page.buttons(), ["▲", "▼", "Report", "Block", "Send"]);
    assert_eq!(page.hinted(Hints::ICON), 4);
    assert_eq!(page.hinted(Hints::HOVER), 1);
    assert_eq!(page.hinted(Hints::SUBMIT), 1);
    assert_eq!(page.hinted(Hints::POSITIVE), 0);
    assert_eq!(page.hinted(Hints::DANGER), 0);
    page.type_text(0, "Great to work with");

    assert!(app.fetched().iter().all(|sent| sent.method == "GET"));

    app.page().press(button(app, "Send"));

    let posted = app
        .fetched()
        .into_iter()
        .filter(|sent| sent.method != "GET")
        .collect::<Vec<_>>();
    let [post] = &posted[..] else {
        panic!("one review went out, not {posted:?}");
    };
    assert_eq!(post.method, "PUT");
    assert_eq!(post.url, format!("{API}/users/{}/reviews", person.id()));
    assert!(post.body.contains("Great to work with"));
    assert!(post.body.contains("reviewdb-token"));
    only_reviewdb(app);
});

scenario!(enter_sends_the_review, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let author = app.user();
    answer(
        app,
        person.id(),
        &[review(5, author.id(), "carol", "Fair trader")],
    );
    app.approve_authorization();
    app.web(
        &format!("{API}/auth"),
        200,
        &json!({ "success": true, "token": "reviewdb-token" }),
    );

    app.profile_tab("Reviews").open(person);
    app.page()
        .press(button(app, "Log in to ReviewDB with Discord"));
    assert!(app.fetched().iter().all(|sent| sent.method == "GET"));

    app.page().submit(0, "Sent with Enter");

    let posted = app
        .fetched()
        .into_iter()
        .filter(|sent| sent.method != "GET")
        .collect::<Vec<_>>();
    let [post] = &posted[..] else {
        panic!("one review went out, not {posted:?}");
    };
    assert_eq!(post.method, "PUT");
    assert_eq!(post.url, format!("{API}/users/{}/reviews", person.id()));
    assert!(post.body.contains("Sent with Enter"));
    only_reviewdb(app);
});

scenario!(a_review_is_shaped_like_a_message, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let author = app.user();
    let mut shown = review(7, author.id(), "alice", "Kind and helpful");
    shown["sender"]["badges"] = json!([
        { "name": "Donor", "icon": "https://cdn.discordapp.com/emojis/1.webp" },
        { "name": "Spin", "icon": "https://badges.vencord.dev/badges/reviewdb/2.gif" },
        { "name": "Elsewhere", "icon": "https://example.com/3.png" },
        { "name": "Bare" },
    ]);
    answer(app, person.id(), &[shown]);

    app.profile_tab("Reviews").open(person);

    let page = app.page();
    assert_eq!(
        page.images(),
        [
            format!("https://cdn.discordapp.com/avatars/{}/a.png", author.id()),
            "https://cdn.discordapp.com/emojis/1.webp".to_owned(),
            "https://badges.vencord.dev/badges/reviewdb/2.gif".to_owned(),
        ]
    );
    assert_eq!(page.hinted(Hints::ROUND), 1);
    assert_eq!(page.hinted(Hints::MESSAGE), 1);
    assert_eq!(page.hinted(Hints::MESSAGE_NAME), 1);
    assert_eq!(page.hinted(Hints::MESSAGE_TIME), 3);
    assert_eq!(page.hinted(Hints::MESSAGE_BODY), 1);
    assert_eq!(page.hinted(Hints::TEXT_SM), 1);
    assert_eq!(page.hinted(Hints::LIST), 1);
    assert_eq!(page.hinted(Hints::CENTER), 0);
    assert_eq!(page.hinted(Hints::HOVER), 0);
    only_reviewdb(app);
});

const GROUPS: &str = "Mutual Groups";
const HER: u64 = 5_001;
const HIM: u64 = 5_002;

fn row_key(id: u64) -> String {
    format!("{id:020}")
}

fn dm_key(id: u64) -> String {
    format!("{:020}:{id:020}", 0)
}

fn known(app: &App, id: u64, username: &str, shown: Option<&str>) {
    app.store(
        "users",
        &row_key(id),
        &json!({ "id": id.to_string(), "username": username, "global_name": shown }),
    );
}

fn chat(app: &App, id: u64, kind: u8, name: Option<&str>, others: &[u64], last: u64) {
    let others = others.iter().map(u64::to_string).collect::<Vec<_>>();
    app.store(
        "channels",
        &dm_key(id),
        &json!({
            "id": id.to_string(),
            "type": kind,
            "name": name,
            "recipient_ids": others,
            "last_message_id": last.to_string(),
        }),
    );
}

scenario!(mutual_groups_list_the_chats_you_share, |app| {
    app.setting("MutualGroupDMs").switch(true);
    known(app, HER, "her", Some("Her Name"));
    known(app, HIM, "him", None);
    chat(app, 71, 3, None, &[HER, HIM], 10);
    chat(app, 72, 3, Some("Crew"), &[HER], 20);
    chat(app, 73, 3, Some("Without her"), &[HIM], 30);
    chat(app, 74, 1, None, &[HER], 40);
    let her = app.user();
    chat(app, 75, 3, Some("Late"), &[her.id()], 50);
    app.menu_row(MenuTarget::User, GROUPS).press(HER);

    let page = app.page();
    assert_eq!(page.title(), "2 Mutual Groups");
    assert_eq!(
        page.texts(),
        ["Crew", "2 Members", "Her Name, him", "3 Members"]
    );
    page.press(button(app, "Open"));
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/72"]);
    assert!(!app.page_open());
    assert!(app.requests().is_empty() && app.fetched().is_empty());
});

scenario!(mutual_groups_say_when_there_are_none, |app| {
    app.setting("MutualGroupDMs").switch(true);
    app.menu_row(MenuTarget::User, GROUPS).press(HER);
    assert_eq!(app.page().title(), "No Mutual Groups");
    assert!(app.page().buttons().is_empty());

    app.setting("MutualGroupDMs").switch(false);
    assert!(!app.has_menu_row(MenuTarget::User, GROUPS));
    assert!(!app.page_open());
});

scenario!(implicit_relationships_come_from_discords_own_list, |app| {
    app.setting("showImplicitRelationships").press();
    assert_eq!(app.toasts(), ["Turn on ImplicitRelationships first"]);

    app.setting("ImplicitRelationships").switch(true);
    known(app, HER, "her", Some("Zoe"));
    known(app, HIM, "him", None);
    known(app, 5_003, "friend", None);
    app.store(
        "relationships",
        &row_key(5_003),
        &json!({ "id": "5003", "type": 1 }),
    );
    chat(app, 81, 1, None, &[HER], 1);
    affinities(app, &[HER, 5_003, 5_004, HIM]);
    app.setting("showImplicitRelationships").press();
    assert_eq!(app.page().texts(), ["Zoe", "her", "him", "him"]);
    assert_eq!(app.page().buttons(), ["Message"]);

    app.setting("sortByAffinity").switch(false);
    app.setting("showImplicitRelationships").press();
    assert_eq!(app.page().texts(), ["him", "him", "Zoe", "her"]);
    app.page().press(button(app, "Message"));
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/81"]);
    assert!(app.requests().is_empty() && app.fetched().is_empty());
});

scenario!(long_lists_grow_by_pages, |app| {
    app.setting("ImplicitRelationships").switch(true);
    let people = (6_000..6_070).collect::<Vec<u64>>();
    for &id in &people {
        known(app, id, &format!("p{id}"), None);
    }
    affinities(app, &people);
    app.setting("showImplicitRelationships").press();
    assert_eq!(app.page().texts().len(), 100);
    app.page().press(button(app, "Show 50 more"));
    assert_eq!(app.page().texts().len(), 140);
    assert!(app.page().buttons().is_empty());
});
