use std::time::Duration;

use phoenix_runtime::MenuTarget;
use plugin_harness::{App, scenario};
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
    assert!(page.texts().contains(&"Kind and helpful"));
    assert!(page.texts().contains(&"alice"));
    assert_eq!(page.buttons(), ["Log in to ReviewDB with Discord"]);
    let fetched = app.fetched();
    assert!(fetched.iter().all(|sent| sent.method == "GET"));
    assert!(fetched.iter().any(|sent| {
        sent.url == format!("{API}/users/{}/reviews?flags=0&offset=0", person.id())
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
    answer(app, person.id(), &[]);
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
    app.page().type_text(0, "Great to work with");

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
