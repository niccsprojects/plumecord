use std::time::Duration;

use phoenix_runtime::{Decoration, Hints, MenuTarget};
use plugin_harness::{Api, App, Change, User, scenario};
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

fn titled(person: User, count: &str) -> String {
    format!("{}'s Reviews{count}", person.username())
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

    app.profile_tab("User Reviews").open(person);

    let page = app.page();
    assert_eq!(page.title(), titled(person, " (1 Review)"));
    assert_eq!(
        page.texts(),
        ["alice", "1 Jan 2026", "Kind and helpful", "1"]
    );
    assert_eq!(page.images().len(), 1);
    assert_eq!(
        page.buttons(),
        [
            "Report",
            "▲",
            "▼",
            "Log in to ReviewDB with Discord"
        ]
    );
    let fetched = app.fetched();
    assert!(fetched.iter().all(|sent| sent.method == "GET"));
    assert!(fetched.iter().any(|sent| {
        sent.url == format!("{API}/users/{}/reviews?flags=0&offset=0", person.id())
    }));
    only_reviewdb(app);
});

scenario!(system_warning_heads_the_list, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let mut warning = review(0, 0, "Warning", "Be respectful to other users");
    warning["type"] = json!(3);
    answer(app, person.id(), &[warning]);

    app.profile_tab("User Reviews").open(person);

    let page = app.page();
    assert_eq!(page.texts(), ["Warning", "Be respectful to other users"]);
    assert_eq!(page.hinted(Hints::LIST), 1);
    assert_eq!(
        page.buttons(),
        ["Log in to ReviewDB with Discord"]
    );

    answer(app, person.id(), &[]);
    app.profile_tab("User Reviews").open(person);
    let page = app.page();
    assert_eq!(page.title(), titled(person, ""));
    assert_eq!(
        page.texts(),
        ["Looks like nobody reviewed this user yet. You could be the first!"]
    );
});

scenario!(the_window_says_whose_reviews_and_how_many, |app| {
    app.setting("ReviewDB").switch(true);
    known(app, HER, "her", Some("Her Name"));
    let author = app.user();
    answer(
        app,
        HER,
        &[
            review(1, author.id(), "bob", "One"),
            review(2, author.id(), "bob", "Two"),
        ],
    );
    app.menu_row(MenuTarget::User, "View Reviews").press(HER);
    assert_eq!(app.page().title(), "her's Reviews (2 Reviews)");

    app.page().press_part(0);
    assert_eq!(
        app.opened(),
        [format!("https://discord.com/users/{}", author.id())]
    );
});

fn section(app: &App, user: u64) -> (Vec<(String, usize)>, bool) {
    let drawn = app.decorations(Decoration::ProfileSection, user);
    let [card] = &drawn[..] else {
        panic!("one card, not {drawn:?}");
    };
    let pieces = card
        .pieces
        .iter()
        .map(|piece| (piece.text.clone(), piece.icons.len()))
        .collect();
    (pieces, card.tint.is_some())
}

scenario!(profiles_show_who_reviewed, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let page = |count: u32, opted_out: bool| {
        let reviews = (1..=count.min(5))
            .map(|id| review(u64::from(id), 5, "bob", "Hi"))
            .collect::<Vec<_>>();
        json!({
            "success": true,
            "reviews": reviews,
            "reviewCount": count,
            "hasNextPage": false,
            "hasOptedOut": opted_out,
        })
    };
    let url = |user: u64| format!("{API}/users/{user}/reviews");
    app.web(&url(person.id()), 200, &page(9, false));
    let face = |text: &str| (text.to_owned(), 1);
    assert_eq!(
        section(app, person.id()),
        (vec![face(""), face(""), face(""), face("+6")], false)
    );
    let asked = app.fetched();
    assert_eq!(asked.len(), 1, "once for each person");
    assert!(asked[0].url.ends_with("?flags=0&limit=4"), "{}", asked[0].url);

    let words = |text: &str| vec![(text.to_owned(), 0)];
    let (nobody, hidden) = (app.user(), app.user());
    app.web(&url(nobody.id()), 200, &page(0, false));
    assert_eq!(section(app, nobody.id()), (words("No reviews yet"), false));
    app.web(&url(hidden.id()), 200, &page(0, true));
    assert_eq!(section(app, hidden.id()), (words("User opted out"), true));

    app.web(&url(nobody.id()), 200, &page(1, false));
    app.profile_tab("User Reviews").open(nobody);
    assert_eq!(section(app, nobody.id()), (vec![face("")], false));

    app.setting("ReviewDB").switch(false);
    assert!(
        app.decorations(Decoration::ProfileSection, person.id())
            .is_empty()
    );
});

scenario!(long_reviews_fold, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let long = "ä".repeat(201);
    answer(app, person.id(), &[review(1, 5, "bob", &long)]);
    app.profile_tab("User Reviews").open(person);
    let short = format!("{}...", "ä".repeat(200));
    assert!(app.page().texts().contains(&short.as_str()));

    assert!(app.page().texts().contains(&"Read more"));
    app.page().press_part(2);
    assert!(app.page().texts().contains(&long.as_str()));
    assert!(!app.page().texts().contains(&"Read more"));
});

scenario!(pages_have_numbers, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    app.web(
        &format!("{API}/users/{}/reviews", person.id()),
        200,
        &json!({
            "success": true,
            "reviews": [review(1, 5, "bob", "Hi")],
            "reviewCount": 420,
            "hasNextPage": true,
        }),
    );
    app.profile_tab("User Reviews").open(person);
    let numbers = || {
        app.page()
            .buttons()
            .into_iter()
            .skip_while(|label| *label != "Back")
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(), ["Back", "1", "2", "3", "4", "5", "Next"]);
    app.page().press(button(app, "5"));
    assert_eq!(numbers(), ["Back", "3", "4", "5", "6", "7", "Next"]);
    assert!(app.fetched().iter().any(|sent| {
        sent.url.starts_with(&format!("{API}/users/{}/", person.id()))
            && sent.url.ends_with("&offset=200")
    }));
    app.page().press(button(app, "7"));
    app.page().press(button(app, "9"));
    assert_eq!(numbers(), ["Back", "5", "6", "7", "8", "9", "Next"]);
});

fn signed_in(app: &App) {
    app.approve_authorization();
    app.web(
        &format!("{API}/auth"),
        200,
        &json!({ "success": true, "token": "reviewdb-token" }),
    );
    app.setting("login").press();
}

scenario!(your_own_review_stands_above_the_input, |app| {
    app.setting("ReviewDB").switch(true);
    signed_in(app);
    let person = app.user();
    let me = app.me();
    answer(
        app,
        person.id(),
        &[
            review(1, me, "myself", "Mine"),
            review(2, 5, "bob", "Theirs"),
        ],
    );
    app.profile_tab("User Reviews").open(person);

    let page = app.page();
    let said = page
        .texts()
        .into_iter()
        .filter(|said| ["Mine", "Theirs"].contains(said))
        .collect::<Vec<_>>();
    assert_eq!(said, ["Theirs", "Mine"]);
    assert_eq!(
        page.buttons(),
        [
            "Report", "▲", "▼",  "Delete", "▲", "▼"
        ]
    );
    page.press(5);
    assert_eq!(
        app.toasts().last().map(String::as_str),
        Some("You cannot vote on your own review.")
    );
    assert!(app.fetched().iter().all(|sent| sent.method == "GET"));
});

scenario!(only_your_own_profile_offers_block_and_delete, |app| {
    app.setting("ReviewDB").switch(true);
    let me = app.me();
    answer(app, me, &[review(2, 5, "bob", "Theirs")]);
    app.menu_row(MenuTarget::User, "View Reviews").press(me);
    assert_eq!(
        app.page().buttons()[..5],
        ["Report", "Block", "Delete", "▲", "▼"]
    );
});

scenario!(a_vote_counts_at_once_and_can_be_taken_back, |app| {
    app.setting("ReviewDB").switch(true);
    signed_in(app);
    let person = app.user();
    answer(app, person.id(), &[review(7, 5, "bob", "Hi")]);
    app.web(
        &format!("{API}/users/{}/reviews/votes", person.id()),
        200,
        &json!({ "success": true, "votes": [] }),
    );
    app.web(
        &format!("{API}/reviews/7/vote"),
        200,
        &json!({ "success": true }),
    );
    app.profile_tab("User Reviews").open(person);
    let score = || app.page().texts().last().map(|&score| score.to_owned());
    assert_eq!(score().as_deref(), Some("1"));
    let loaded = app.fetched().len();

    app.page().press(button(app, "▼"));
    assert_eq!(score().as_deref(), Some("0"));
    assert_eq!(app.page().hinted(Hints::DANGER), 1);
    app.page().press(button(app, "▲"));
    assert_eq!(score().as_deref(), Some("2"));
    app.page().press(button(app, "▲"));
    assert_eq!(score().as_deref(), Some("1"));
    let sent = app.fetched().split_off(loaded);
    let methods = sent.iter().map(|sent| &*sent.method).collect::<Vec<_>>();
    assert_eq!(methods, ["POST", "POST", "DELETE"]);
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
    assert_eq!(page.title(), titled(person, " (1 Review)"));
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
    assert_eq!(page.title(), "Server Reviews (1 Review)");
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

    app.profile_tab("User Reviews").open(person);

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
        app.profile_tab("User Reviews").open(person);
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
    assert_eq!(app.tabs(), ["User Reviews"]);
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

    app.profile_tab("User Reviews").open(person);
    assert!(
        app.fetched()
            .iter()
            .all(|sent| !sent.url.starts_with(&format!("{API}/auth")))
    );

    app.page()
        .press(button(app, "Log in to ReviewDB with Discord"));
    let page = app.page();
    assert_eq!(page.buttons(), ["Report", "▲", "▼"]);
    assert_eq!(page.hinted(Hints::ICON), 3);
    assert_eq!(page.hinted(Hints::HOVER), 1);
    assert_eq!(page.hinted(Hints::SUBMIT), 1);
    assert_eq!(page.hinted(Hints::POSITIVE), 0);
    assert_eq!(page.hinted(Hints::DANGER), 0);
    page.type_text(0, "Great to work with");

    assert!(app.fetched().iter().all(|sent| sent.method == "GET"));

    app.page().submit(0, "Great to work with");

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

    app.profile_tab("User Reviews").open(person);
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

    app.profile_tab("User Reviews").open(person);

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
    assert_eq!(page.hinted(Hints::MESSAGE_NAME), 2);
    assert_eq!(page.hinted(Hints::MESSAGE_TIME), 1);
    assert_eq!(page.hinted(Hints::MESSAGE_BODY), 1);
    assert_eq!(page.hinted(Hints::TEXT_SM), 0);
    assert_eq!(page.hinted(Hints::LIST), 1);
    assert_eq!(page.hinted(Hints::CENTER), 0);
    assert_eq!(page.hinted(Hints::HOVER), 1);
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
    assert!(!app.has_menu_row(MenuTarget::User, GROUPS));
    let drawn = app.decorations(Decoration::ProfileSection, HER);
    let pieces = &drawn[0].pieces;
    assert_eq!(pieces[0].text, "2 Mutual Groups");
    assert_eq!(pieces.len(), 3);
    app.profile_tab(GROUPS).open(app.person(HER));

    let page = app.page();
    assert_eq!(page.title(), "2 Mutual Groups");
    assert_eq!(
        page.texts(),
        ["Crew", "2 Members", "Her Name, him", "3 Members"]
    );
    page.press_part(0);
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/72"]);
    assert!(!app.page_open());
    assert!(app.requests().is_empty() && app.fetched().is_empty());
});

scenario!(mutual_groups_say_when_there_are_none, |app| {
    app.refuse("profile-section");
    app.setting("MutualGroupDMs").switch(true);
    app.menu_row(MenuTarget::User, GROUPS).press(HER);
    assert_eq!(app.page().title(), "No Mutual Groups");
    assert_eq!(app.page().hinted(Hints::PRESS), 0);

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
    app.setting("sortByAffinity").switch(false);
    app.setting("showImplicitRelationships").press();
    assert_eq!(app.page().texts(), ["him", "him", "Zoe", "her"]);
    app.page().press_part(1);
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/81"]);
    app.setting("showImplicitRelationships").press();
    app.page().press_part(0);
    let him = format!("https://discord.com/users/{HIM}");
    assert_eq!(app.opened().last(), Some(&him));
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
