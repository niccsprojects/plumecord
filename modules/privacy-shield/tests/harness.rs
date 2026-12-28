use std::time::Duration;

use phoenix_runtime::Tweak;
use phoenix_runtime::discord::{RequestAction, observe_request};
use plugin_harness::{App, Message, Routine, scenario};
use serde_json::{Value, json};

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

fn report(app: &App, events: &Value) -> Option<Value> {
    posts(app, "/science", &json!({ "token": "t", "events": events }))
}

fn posts(app: &App, path: &str, body: &Value) -> Option<Value> {
    let body = body.to_string();
    let url = format!("https://discord.com/api/v9{path}");
    let action = observe_request("POST", &url, &[], body.as_bytes()).now_or_pass();
    app.elapse(Duration::ZERO);
    match action {
        RequestAction::Pass => serde_json::from_str(&body).ok(),
        RequestAction::Replace(body) | RequestAction::Rewrite { body, .. } => {
            serde_json::from_slice(&body).ok()
        }
        RequestAction::Drop | RequestAction::Respond { .. } => None,
    }
}

scenario!(what_badges_count_still_goes_out, |app| {
    app.setting("NoTrack").switch(true);
    let game = json!({ "type": "launch_game", "properties": { "game": "a" } });
    let stream = |context: &str, participant: &str| {
        json!({
            "type": "video_stream_started",
            "properties": { "context": context, "participant_type": participant },
        })
    };
    let click = json!({ "type": "channel_opened", "properties": {} });
    let sent = report(
        app,
        &json!([
            click,
            game,
            stream("stream", "streamer"),
            stream("stream", "receiver"),
            stream("default", "streamer"),
        ]),
    )
    .expect("the badge events go out");
    assert_eq!(sent["events"], json!([game, stream("stream", "streamer")]));
    assert_eq!(sent["token"], "t");
    assert_eq!(report(app, &json!([click])), None);

    app.setting("allowBadgeTracking").switch(false);
    assert_eq!(report(app, &json!([game])), None);
});

scenario!(lets_through_what_is_switched_off, |app| {
    app.setting("NoTrack").switch(true);
    app.setting("metrics").switch(false);

    assert!(!app.reports(Routine::Analytics));
    assert!(app.reports(Routine::Metrics));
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
    assert_eq!(
        app.send("https://www.tiktok.com/@sunbird?_r=1&_t=abc&lang=en")
            .as_deref(),
        Some("https://www.tiktok.com/@sunbird?lang=en")
    );
});

const LIST: &str = include_str!("../src/clearurls/data.min.json");

fn listed_link(rules: &Value) -> Option<(String, String)> {
    let host = rules["urlPattern"]
        .as_str()?
        .strip_prefix(r"^https?:\/\/(?:[a-z0-9-]+\.)*?")?
        .replace(r"(?:\.[a-z]{2,}){1,}", ".com")
        .replace(r"\.", ".");
    let plain = |text: &str, more: char| {
        text.chars()
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == more)
    };
    let host = Some(host).filter(|host| {
        host.contains('.') && host.split('.').all(|part| !part.is_empty() && plain(part, '-'))
    })?;
    let rule = rules["rules"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|rule| plain(rule, '_'))?;
    let page = format!("https://www.{host}/page");
    Some((
        format!("{page}?{rule}=1&keep_me=2"),
        format!("{page}?keep_me=2"),
    ))
}

scenario!(cleans_every_site_of_the_list, |app| {
    app.setting("ClearUrls").switch(true);
    let list: Value = serde_json::from_str(LIST).expect("the list is JSON");
    let links = list["providers"]
        .as_object()
        .expect("the list has sites")
        .values()
        .filter_map(listed_link)
        .collect::<Vec<_>>();
    assert!(links.len() > 100, "{}", links.len());
    for (link, clean) in links {
        assert_eq!(app.send(&link), Some(clean));
    }
    let unread = phoenix_runtime::console::lines()
        .iter()
        .any(|line| line.text.contains("a rule of the list is not read"));
    assert!(!unread);
});

scenario!(leaves_links_the_list_spares, |app| {
    app.setting("ClearUrls").switch(true);
    for link in [
        "https://accounts.google.com/x?utm_source=a",
        "https://accounts.google.com/x?client=a",
        "https://cdn.discordapp.com/attachments/1/2/a.png?ex=1&is=2&hm=3",
    ] {
        assert_eq!(app.send(link).as_deref(), Some(link));
    }
});

scenario!(strips_trackers_from_an_edit, |app| {
    assert_eq!(app.edit(LINK), LINK);
    app.setting("ClearUrls").switch(true);

    assert_eq!(app.edit(LINK), CLEAN);
    assert_eq!(app.edit("no link"), "no link");
});

scenario!(cleans_links_of_a_new_forum_post, |app| {
    app.setting("ClearUrls").switch(true);
    let post = |text: &str| json!({ "name": "Look", "message": { "content": text } });
    assert_eq!(
        posts(app, "/channels/1/threads", &post(LINK)),
        Some(post(CLEAN))
    );
});

scenario!(gives_an_upload_seven_random_characters, |app| {
    app.setting("AnonymiseFileNames").switch(true);

    let names = app.upload(&["holiday-in-rome.png"]);

    let [name] = &names[..] else {
        panic!("one file went up as {names:?}");
    };
    let stem = name.strip_suffix(".png").expect("the extension stays");
    assert_eq!(stem.len(), 7);
    assert!(stem.bytes().all(|byte| byte.is_ascii_alphanumeric()));
});

const ANONYMOUS: &str = "Using anonymous file name";
const NORMAL: &str = "Using normal file name";

scenario!(the_choice_at_sending_counts, |app| {
    app.setting("AnonymiseFileNames").switch(true);
    app.setting("method").pick("consistent");
    let press = |label: &str, name: &str| {
        app.action_labeled(label).press(&Message::new(7).file(name));
    };
    press(ANONYMOUS, "late.png");
    assert_eq!(app.upload(&["late.png", "kept.png"]), ["late.png", "image.png"]);
    press(NORMAL, "late.png");
    press(ANONYMOUS, "kept.png");

    let sent = app.sends_files(&[("late.png", "up/1/late.png"), ("kept.png", "up/2/image.png")]);
    assert_eq!(sent, ["image.png", "kept.png"]);
    let again = app.sends_files(&[("kept.png", "up/3/image.png")]);
    assert_eq!(again, ["image.png"], "the choice ends with the message");
});

scenario!(files_of_forum_posts_and_commands_lose_their_names_too, |app| {
    app.setting("AnonymiseFileNames").switch(true);
    app.setting("method").pick("consistent");
    let file = |name: &str, stored: &str| {
        json!({ "filename": name, "title": "Holiday in Rome", "uploaded_filename": stored })
    };
    let holiday = || file("holiday-in-rome.png", "up/1/image.png");
    let post = |file: Value| json!({ "name": "Rome", "message": { "attachments": [file] } });

    assert_eq!(app.upload(&["holiday-in-rome.png"]), ["image.png"]);
    let sent = posts(
        app,
        "/channels/1/threads?use_nested_fields=true",
        &post(holiday()),
    )
    .expect("the post is sent");
    assert_eq!(sent["message"]["attachments"][0]["filename"], "image.png");
    assert!(!sent.to_string().contains("oliday"), "{sent}");
    assert_eq!(sent["name"], "Rome");

    let command = json!({ "type": 2, "data": { "attachments": [holiday()] } });
    let sent = posts(app, "/interactions", &command).expect("the command is sent");
    assert!(!sent.to_string().contains("oliday"), "{sent}");

    app.action_labeled(ANONYMOUS)
        .press(&Message::new(7).file("cv.pdf"));
    let kept = post(file("cv.pdf", "up/2/cv.pdf"));
    assert_eq!(posts(app, "/channels/1/threads", &kept), Some(kept));
});

scenario!(every_upload_is_a_spoiler_also_under_its_own_name, |app| {
    app.setting("AnonymiseFileNames").switch(true);
    app.setting("anonymiseByDefault").switch(false);
    let sent = |app: &App| app.sends_files(&[("cv.png", "up/1/cv.png")]);
    assert_eq!(sent(app), ["cv.png"]);

    app.setting("spoilerMessages").switch(true);
    assert_eq!(sent(app), ["SPOILER_cv.png"]);
});

scenario!(holds_the_rpc_server_off_only_while_no_rpc_is_on, |app| {
    app.setting("NoTrack").switch(true);
    assert_eq!(app.tweaks(), []);

    app.setting("NoRPC").switch(true);
    assert_eq!(app.tweaks(), [Tweak::NoRpcServer]);

    app.setting("NoRPC").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(log_never_holds_message_text, |app| {
    app.setting("ClearUrls").switch(true);

    assert_eq!(
        app.send("secret https://x.com/a?utm_source=b").as_deref(),
        Some("secret https://x.com/a")
    );
    let texts = show_blocked(app);

    assert!(
        texts.windows(2).any(|two| {
            two[0] == "x.com: utm_source" && two[1].starts_with("Tracker in a link you sent, ")
        }),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .all(|text| !text.contains("secret") && !text.contains("utm_source=b")),
        "{texts:?}"
    );
});

scenario!(debug_info_is_copied_and_never_sent, |app| {
    phoenix_runtime::debug::copy();

    let copied = app.copied();
    assert_eq!(copied.len(), 1);
    assert!(copied[0].contains("privacy-shield"), "{copied:?}");
    assert_eq!(app.toasts(), ["Debug info copied"]);
    assert!(app.requests().is_empty(), "{:?}", app.requests());
    assert!(app.fetched().is_empty(), "{:?}", app.fetched());
});
