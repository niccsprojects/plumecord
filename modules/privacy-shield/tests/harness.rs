use std::time::Duration;

use phoenix_runtime::Tweak;
use plugin_harness::{App, Event, Message, Routine, scenario};

const LINK: &str = "https://example.com/post?utm_source=mail&id=3";
const CLEAN: &str = "https://example.com/post?id=3";

fn show_blocked(app: &App) -> Vec<String> {
    phoenix_runtime::press("privacy-shield", "showBlocked");
    app.elapse(Duration::ZERO);
    let page = app.page();
    assert_eq!(page.title(), "Blocked by Privacy Shield");
    assert_eq!(page.buttons(), ["Refresh", "Clear"]);
    page.texts().into_iter().map(str::to_owned).collect()
}

scenario!(keeps_analytics_and_metrics_from_discord, |app| {
    app.setting("NoTrack").switch(true);

    assert!(!app.reports(Routine::Analytics));
    assert!(!app.reports(Routine::Metrics));
    assert!(app.reports(Routine::Typing));
});

scenario!(lets_through_what_is_switched_off, |app| {
    app.setting("NoTrack").switch(true);
    app.setting("metrics").switch(false);

    assert!(!app.reports(Routine::Analytics));
    assert!(app.reports(Routine::Metrics));
});

scenario!(strips_trackers_every_site_uses, |app| {
    app.setting("ClearUrls").switch(true);

    assert_eq!(app.send(LINK).as_deref(), Some(CLEAN));
});

scenario!(strips_a_share_id_only_where_it_tracks, |app| {
    app.setting("ClearUrls").switch(true);

    assert_eq!(
        app.send("https://x.com/sunbird/status/1?s=20&t=abc")
            .as_deref(),
        Some("https://x.com/sunbird/status/1")
    );
    assert_eq!(
        app.send("https://youtu.be/abc?t=42&si=xyz").as_deref(),
        Some("https://youtu.be/abc?t=42")
    );
});

scenario!(keeps_a_link_with_nothing_to_strip, |app| {
    app.setting("ClearUrls").switch(true);

    assert_eq!(
        app.send("see https://example.com/post?id=3").as_deref(),
        Some("see https://example.com/post?id=3")
    );
});

scenario!(strips_trackers_from_a_message_someone_else_sent, |app| {
    app.setting("ClearUrls").switch(true);
    let message = Message::new(900).saying(LINK);

    let shown = app
        .receive(Event::MessageCreate, &message)
        .expect("Discord takes the message");

    assert_eq!(shown.content(), CLEAN);
});

scenario!(gives_an_upload_ten_random_characters, |app| {
    app.setting("AnonymiseFileNames").switch(true);

    let names = app.upload(&["holiday-in-rome.png"]);

    let [name] = &names[..] else {
        panic!("one file went up as {names:?}");
    };
    let stem = name.strip_suffix(".png").expect("the extension stays");
    assert_eq!(stem.len(), 10);
    assert!(stem.bytes().all(|byte| byte.is_ascii_alphanumeric()));
});

scenario!(gives_every_upload_the_set_name, |app| {
    app.setting("AnonymiseFileNames").switch(true);
    app.setting("method").pick("consistent");
    app.setting("prefix").text("up_");

    assert_eq!(
        app.upload(&["holiday-in-rome.png", "notes.txt"]),
        ["up_image.png", "up_image.txt"]
    );
});

scenario!(timestamp_names_follow_the_date_format, |app| {
    app.setting("AnonymiseFileNames").switch(true);
    app.setting("method").pick("timestamp");
    app.setting("dateFormat").text("on_%Y-%m-%d at %H.%M");

    let names = app.upload(&["holiday-in-rome.png"]);

    let [name] = &names[..] else {
        panic!("one file went up as {names:?}");
    };
    let stamp = name
        .strip_prefix("on_")
        .and_then(|rest| rest.strip_suffix(".png"))
        .unwrap_or_else(|| panic!("{name} keeps the prefix and the extension"));
    let fields: Vec<&str> = stamp.split('-').collect();
    let [year, month, rest] = fields[..] else {
        panic!("{stamp} is no date");
    };
    assert!(
        year.parse::<u32>().is_ok_and(|year| year >= 2026),
        "{stamp}"
    );
    assert!(
        month
            .parse::<u32>()
            .is_ok_and(|month| (1..=12).contains(&month)),
        "{stamp}"
    );
    assert_eq!(rest.len(), 2 + "at".len() + 4, "{stamp}");
    assert!(rest[2..].starts_with("at"), "{stamp}");
    assert!(
        rest.bytes()
            .filter(|byte| !byte.is_ascii_alphabetic())
            .all(|byte| byte.is_ascii_digit()),
        "{stamp}"
    );
});

scenario!(a_toggle_that_is_off_holds_no_hook, |app| {
    app.setting("ClearUrls").switch(true);

    assert!(app.reports(Routine::Analytics));
    assert!(app.reports(Routine::Metrics));
    assert_eq!(
        app.upload(&["holiday-in-rome.png"]),
        ["holiday-in-rome.png"]
    );

    app.setting("NoTrack").switch(true);
    assert!(!app.reports(Routine::Analytics));

    app.setting("NoTrack").switch(false);
    assert!(app.reports(Routine::Analytics));
});

scenario!(holds_the_rpc_server_off_only_while_no_rpc_is_on, |app| {
    app.setting("NoTrack").switch(true);
    assert_eq!(app.tweaks(), []);

    app.setting("NoRPC").switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoRpcServer]);

    app.setting("NoRPC").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(keeps_working_where_the_rpc_server_cannot_be_held_off, |app| {
    app.refuse("no-rpc-server");
    app.setting("NoRPC").switch(true);
    app.setting("NoTrack").switch(true);

    assert_eq!(app.tweaks(), []);
    assert!(app.running());
    assert!(!app.reports(Routine::Analytics));
});

scenario!(blocking_makes_no_requests, |app| {
    app.setting("NoTrack").switch(true);
    app.setting("ClearUrls").switch(true);
    app.setting("AnonymiseFileNames").switch(true);

    assert!(!app.reports(Routine::Analytics));
    assert!(!app.reports(Routine::Metrics));
    assert_eq!(app.send(LINK).as_deref(), Some(CLEAN));
    let shown = app
        .receive(Event::MessageCreate, &Message::new(900).saying(LINK))
        .expect("Discord takes the message");
    assert_eq!(shown.content(), CLEAN);
    assert_eq!(app.upload(&["holiday-in-rome.png"]).len(), 1);

    assert_eq!(app.requests(), Vec::new());
});

scenario!(blocked_request_shows_in_the_log, |app| {
    app.setting("NoTrack").switch(true);
    assert!(!app.reports(Routine::Analytics));

    let texts = show_blocked(app);

    assert!(texts.iter().any(|text| text == "Analytics event  1"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|text| text.ends_with("  Analytics event  POST /science")),
        "{texts:?}"
    );
});

scenario!(log_never_holds_message_text, |app| {
    app.setting("ClearUrls").switch(true);

    assert_eq!(
        app.send("secret https://x.com/a?utm_source=b").as_deref(),
        Some("secret https://x.com/a")
    );
    let texts = show_blocked(app);

    assert!(
        texts
            .iter()
            .any(|text| text.ends_with("  Tracker in a link you sent  x.com: utm_source")),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .all(|text| !text.contains("secret") && !text.contains("utm_source=b")),
        "{texts:?}"
    );
});

scenario!(totals_survive_a_restart, |app| {
    app.setting("NoTrack").switch(true);
    assert!(!app.reports(Routine::Analytics));

    app.restart();
    let texts = show_blocked(app);

    assert!(texts.iter().any(|text| text == "Analytics event  1"), "{texts:?}");
    assert!(
        texts.iter().all(|text| !text.contains("POST /science")),
        "{texts:?}"
    );
});

scenario!(clear_empties_the_page, |app| {
    app.setting("NoTrack").switch(true);
    app.setting("AnonymiseFileNames").switch(true);
    assert!(!app.reports(Routine::Analytics));
    assert_eq!(app.upload(&["a.png", "b.png"]).len(), 2);
    let texts = show_blocked(app);
    assert!(
        texts
            .iter()
            .any(|text| text.ends_with("  Upload name  2 uploads renamed")),
        "{texts:?}"
    );

    app.page().press(1);

    let texts = app
        .page()
        .texts()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert!(
        texts.iter().any(|text| text
            == "Nothing blocked yet. Turn on a toggle and use Discord for a moment."),
        "{texts:?}"
    );
    assert!(texts.iter().any(|text| text == "Analytics event  0"), "{texts:?}");
    assert!(texts.iter().all(|text| !text.contains("POST")), "{texts:?}");
});
