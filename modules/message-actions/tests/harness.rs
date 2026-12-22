use phoenix_runtime::{MenuTarget, Tweak};
use plugin_harness::{Api, App, Method, Read, scenario};
use serde_json::{Value, json};
use std::time::Duration;

const HER: u64 = 420;
const LINK: &str = "https://example.com/watch";

fn link_request() -> Api {
    Api::Other {
        method: Method::Get,
        path: format!("/users/{HER}/sessions/abc/activities/77/metadata"),
    }
}

fn watching(app: &App, label: &str) {
    app.event(
        "PRESENCE_UPDATE",
        &json!({
            "user": { "id": HER.to_string() },
            "status": "online",
            "activities": [
                { "name": "Custom Status", "type": 4 },
                {
                    "name": "A stream",
                    "type": 0,
                    "session_id": "abc",
                    "application_id": "77",
                    "buttons": [label],
                },
            ],
        }),
    );
}

fn opens_profile(app: &App, profile: &Value) {
    let _: Value = app.reads(Read::Profile { user: HER }, profile);
}

fn rows(app: &App) -> Vec<String> {
    let row = app.menu_row(MenuTarget::User, "Copy");
    row.rows(HER).into_iter().map(|(_, label)| label).collect()
}

fn press(app: &App, label: &str) {
    let row = app.menu_row(MenuTarget::User, "Copy");
    let (at, _) = row
        .rows(HER)
        .into_iter()
        .find(|(_, shown)| shown == label)
        .unwrap_or_else(|| panic!("no {label}"));
    row.press_row(at, HER);
}

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
    assert!(!app.has_menu_row(MenuTarget::User, "Copy"));
});

scenario!(search_results_get_plumecords_rows, |app| {
    app.setting("FullSearchContext").switch(true);
    assert_eq!(app.tweaks(), [Tweak::FullSearchContext]);

    app.setting("FullSearchContext").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(missing_search_menu_keeps_the_rest, |app| {
    app.refuse("full-search-context");
    app.setting("FullSearchContext").switch(true);
    app.setting("CopyUserMention").switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.has_menu_row(MenuTarget::User, "Copy"));
    assert!(
        app.stored()
            .contains("the menu of search results was not found")
    );
});

scenario!(copy_mention_copies_markup, |app| {
    app.setting("CopyUserMention").switch(true);
    assert_eq!(rows(app), ["Copy mention", "Copy profile link"]);

    press(app, "Copy mention");
    press(app, "Copy profile link");
    assert_eq!(
        app.copied(),
        ["<@420>", "https://discord.com/users/420"]
    );
    assert_eq!(app.requests(), []);

    app.setting("CopyUserMention").switch(false);
    assert!(!app.has_menu_row(MenuTarget::User, "Copy"));
});

scenario!(copy_submenu_lists_only_what_applies, |app| {
    for toggle in ["CopyUserMention", "CopyStatusUrls", "CopyProfileColors"] {
        app.setting(toggle).switch(true);
    }
    watching(app, "Watch");
    opens_profile(
        app,
        &json!({ "user_profile": { "theme_colors": [0x12_3456, 0xff] } }),
    );
    assert_eq!(
        rows(app),
        [
            "Copy mention",
            "Copy profile link",
            "Copy link: Watch",
            "Copy profile colors",
        ]
    );

    press(app, "Copy profile colors");
    assert_eq!(app.copied(), ["#123456, #0000ff"]);

    opens_profile(app, &json!({ "user_profile": { "theme_colors": null } }));
    app.setting("CopyUserMention").switch(false);
    assert_eq!(rows(app), ["Copy profile link", "Copy link: Watch"]);
});

scenario!(copy_submenu_hides_with_nothing_to_copy, |app| {
    app.setting("CopyStatusUrls").switch(true);
    app.setting("CopyProfileColors").switch(true);
    let row = app.menu_row(MenuTarget::User, "Copy");
    assert!(!row.shown_on(HER));

    watching(app, "Watch");
    assert!(row.shown_on(HER));
    assert!(!row.shown_on(HER + 1));

    app.event(
        "PRESENCE_UPDATE",
        &json!({ "user": { "id": HER.to_string() }, "status": "online", "activities": [] }),
    );
    assert!(!row.shown_on(HER));
});

scenario!(status_links_are_asked_once, |app| {
    app.setting("CopyStatusUrls").switch(true);
    app.answer(link_request(), 200, &json!({ "button_urls": [LINK] }));
    watching(app, "Watch");
    let _ = rows(app);
    assert_eq!(app.requests(), [], "opening the menu asks nothing");

    press(app, "Copy link: Watch");
    press(app, "Copy link: Watch");
    assert_eq!(app.copied(), [LINK, LINK]);
    assert_eq!(app.requests(), [link_request()]);

    watching(app, "Watch the next one");
    press(app, "Copy link: Watch the next one");
    app.elapse(Duration::from_secs(2));
    assert_eq!(app.requests().len(), 2, "a new activity has a new link");
});

scenario!(refused_status_link_is_not_asked_again, |app| {
    app.setting("CopyStatusUrls").switch(true);
    app.reply(link_request(), 404);
    watching(app, "Watch");
    press(app, "Copy link: Watch");
    app.elapse(Duration::from_secs(5));
    press(app, "Copy link: Watch");
    assert_eq!(app.requests().len(), 1);
    assert_eq!(app.copied(), Vec::<String>::new());
    assert_eq!(app.toasts().len(), 2);
});

scenario!(status_link_that_is_no_web_link_is_not_copied, |app| {
    app.setting("CopyStatusUrls").switch(true);
    app.answer(
        link_request(),
        200,
        &json!({ "button_urls": ["javascript:alert(1)"] }),
    );
    watching(app, "Watch");
    press(app, "Copy link: Watch");
    assert_eq!(app.copied(), Vec::<String>::new());
});
