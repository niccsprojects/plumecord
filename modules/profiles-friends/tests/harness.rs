use std::time::Duration;

use phoenix_runtime::{Decoration, Hints, MenuTarget};
use plugin_harness::{Api, App, Change, Read, User, scenario};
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

scenario!(a_lost_connection_names_nobody, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    app.profile_tab("User Reviews").open(person);

    let shown = app.page().texts().join(" ");
    assert!(shown.contains("ReviewDB could not be reached"), "{shown}");
    let logged = phoenix_runtime::console::lines();
    for said in logged.into_iter().map(|line| line.text).chain([shown]) {
        assert!(!said.contains("manti.vendicated.dev"), "{said}");
    }
});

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
        ["alice", "Jan 1, 2026", "Kind and helpful", "1"]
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

scenario!(a_page_that_loads_takes_the_error_away, |app| {
    app.setting("ReviewDB").switch(true);
    let person = app.user();
    let url = format!("{API}/users/{}/reviews", person.id());
    let reviews = json!({
        "success": true,
        "reviews": [review(1, 5, "bob", "Hi")],
        "reviewCount": 420,
        "hasNextPage": true,
    });
    let failed = || app.page().texts().join(" ").contains("Couldn't load reviews");
    app.web(&url, 200, &reviews);
    app.profile_tab("User Reviews").open(person);
    app.web(&url, 500, &json!({ "success": false, "message": "busy" }));
    app.page().press(button(app, "2"));
    assert!(failed());
    app.web(&url, 200, &reviews);
    app.page().press(button(app, "3"));
    assert!(!failed());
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
    assert_eq!(page.hinted(Hints::POSITIVE), 1);
    assert_eq!(page.hinted(Hints::DANGER), 0);
    page.type_text(0, "Great to work with");

    assert!(app.fetched().iter().all(|sent| sent.method == "GET"));

    app.page().submit(0, "Great to trade with");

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
    assert!(post.body.contains("Great to trade with"));
    assert!(post.body.contains("reviewdb-token"));
    only_reviewdb(app);
});

scenario!(a_draft_is_never_posted_by_another_account, |app| {
    app.setting("ReviewDB").switch(true);
    let (me, other) = (app.me(), app.me() + 1);
    signed_in(app);
    app.accounts(other, true);
    signed_in(app);
    app.accounts(me, true);
    let person = app.user();
    answer(app, person.id(), &[]);
    let tab = app.profile_tab("User Reviews");
    tab.open(person);
    tab.open(person);
    let page = app.page();
    page.type_text(0, "Great to work with");
    app.accounts(other, true);
    page.submit(0, "Great to work with");
    assert!(app.fetched().iter().all(|sent| sent.method == "GET"));

    app.accounts(me, true);
    tab.open(person);
    tab.open(person);
    app.page().submit(0, "Great to work with");
    let posted = app
        .fetched()
        .into_iter()
        .filter(|sent| sent.method == "PUT")
        .count();
    assert_eq!(posted, 1, "my own press still goes out");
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

scenario!(long_lists_grow_by_pages, |app| {
    app.setting("MutualGroupDMs").switch(true);
    known(app, HER, "her", None);
    for id in 100..170 {
        chat(app, id, 3, Some("Crew"), &[HER], id);
    }
    app.profile_tab(GROUPS).open(app.person(HER));
    assert_eq!(app.page().texts().len(), 100);
    app.page().press(button(app, "Show 50 more"));
    assert_eq!(app.page().texts().len(), 140);
    assert!(app.page().buttons().is_empty());
});

fn opens(app: &App, user: u64, accounts: &Value) {
    let _: Value = app.reads(
        Read::Profile { user },
        &json!({
            "user": { "id": user.to_string(), "username": "her" },
            "user_profile": { "theme_colors": [0x0011_2233, 5] },
            "connected_accounts": accounts,
        }),
    );
}

fn linked(platform: &str, id: &str, name: &str) -> Value {
    json!({ "type": platform, "id": id, "name": name, "verified": false })
}

fn icons(app: &App, user: u64) -> Vec<(String, Vec<String>)> {
    app.decorations(Decoration::ProfileSection, user)
        .iter()
        .flat_map(|drawn| &drawn.pieces)
        .map(|piece| {
            let uris = piece.icons.iter().filter_map(|icon| icon.uri.clone());
            (piece.text.clone(), uris.collect())
        })
        .collect()
}

scenario!(linked_accounts_show_without_a_request, |app| {
    opens(app, HER, &json!([linked("steam", "1", "early")]));
    app.setting("ShowConnections").switch(true);
    assert!(icons(app, HER).is_empty());

    let mut steam = linked("steam", "765", "Her");
    steam["verified"] = json!(true);
    opens(app, HER, &json!([steam, linked("riotgames", "9", "Her#EU")]));
    let seen = |uris: &[&str]| uris.iter().map(|uri| (*uri).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        icons(app, HER),
        [
            (
                "Her".to_owned(),
                seen(&[
                    "sunbird:account/32/6/popout/steam",
                    "sunbird:verified",
                    "sunbird:opens"
                ])
            ),
            (
                "Her#EU".to_owned(),
                seen(&["sunbird:account/32/6/popout/riotgames"])
            ),
        ]
    );
    let drawn = app.decorations(Decoration::ProfileSection, HER);
    assert_eq!(drawn[0].pieces[0].icons[0].color, Some(0xFF11_2233));

    app.setting("iconSize").number(500.0);
    app.setting("iconSpacing").pick("roomy");
    app.setting("showOnModal").switch(true);
    assert_eq!(
        icons(app, HER)[1].1,
        ["sunbird:account/128/8/full/riotgames"]
    );

    opens(app, HER, &json!([]));
    assert!(icons(app, HER).is_empty());
    assert!(app.requests().is_empty() && app.fetched().is_empty());
    app.setting("ShowConnections").switch(false);
    assert!(app.decorations(Decoration::ProfileSection, HER).is_empty());
});

scenario!(an_account_opens_its_page_or_is_copied, |app| {
    app.setting("ShowConnections").switch(true);
    let cases = [
        ("steam", Some("https://steamcommunity.com/profiles/i%2Fd")),
        ("spotify", Some("https://open.spotify.com/user/i%2Fd")),
        ("youtube", Some("https://www.youtube.com/channel/i%2Fd")),
        ("roblox", Some("https://roblox.com/users/i%2Fd/profile")),
        ("github", Some("https://github.com/h%20%C3%AB")),
        ("twitter", Some("https://x.com/h%20%C3%AB")),
        ("tiktok", Some("https://www.tiktok.com/@h%20%C3%AB")),
        ("xbox", Some("https://www.xbox.com/en-US/play/user/h%20%C3%AB")),
        ("playstation", None),
        ("mastodon", None),
        ("something-new", None),
    ];
    let accounts = cases
        .iter()
        .map(|(platform, _)| linked(platform, "i/d", "h ë"))
        .chain([
            linked("domain", "example.org", "example.org"),
            linked("bluesky", "did:plc:abc", "her.example"),
        ])
        .collect::<Vec<_>>();
    opens(app, HER, &json!(accounts));
    for at in 0..accounts.len() {
        app.press_decoration(Decoration::ProfileSection, HER, at);
    }
    let pages = cases
        .iter()
        .filter_map(|&(_, page)| page)
        .chain(["https://example.org/", "https://bsky.app/profile/did:plc:abc"])
        .collect::<Vec<_>>();
    assert_eq!(app.opened(), pages);
    assert_eq!(app.copied(), ["h ë"; 3]);
    assert_eq!(app.toasts(), ["Copied to clipboard"; 3]);
    app.press_decoration(Decoration::ProfileSection, HER, 99);
    assert_eq!(app.opened().len(), pages.len());
});

scenario!(linked_accounts_stand_before_the_reviews, |app| {
    app.setting("ReviewDB").switch(true);
    app.setting("ShowConnections").switch(true);
    answer(app, HER, &[review(1, 5, "bob", "Hi")]);
    opens(app, HER, &json!([linked("twitch", "1", "her")]));
    let first = icons(app, HER).remove(0);
    assert_eq!(first.0, "her");
});

scenario!(blocked_reviewers_are_listed_in_both_shapes, |app| {
    app.setting("ReviewDB").switch(true);
    app.approve_authorization();
    app.web(
        &format!("{API}/auth"),
        200,
        &json!({ "success": true, "token": "reviewdb-token" }),
    );
    phoenix_runtime::press("profiles-friends", "login");
    app.elapse(Duration::ZERO);
    let rude = json!({ "discordID": "77", "username": "rude" });
    for reply in [json!([rude]), json!({ "success": true, "users": [rude] })] {
        app.web(&format!("{API}/blocks"), 200, &reply);
        let before = app.fetched().len();
        app.pick(0);
        phoenix_runtime::press("profiles-friends", "blocks");
        app.elapse(Duration::ZERO);

        let sent = app.fetched().split_off(before);
        assert!(
            sent.iter()
                .any(|sent| sent.method == "PATCH" && sent.body.contains("unblock")),
            "{reply}: {sent:?}"
        );
    }
});
