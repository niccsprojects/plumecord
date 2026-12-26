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

fn signed_in(app: &App) {
    app.approve_authorization();
    app.web(
        &format!("{API}/auth"),
        200,
        &json!({ "success": true, "token": "reviewdb-token" }),
    );
    app.setting("login").press();
}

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
