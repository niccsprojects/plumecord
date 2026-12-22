use phoenix_runtime::{MenuTarget, Tweak};
use plugin_harness::{Api, App, Message, Method, Read, scenario};
use serde_json::{Value, json};
use std::path::PathBuf;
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

const CDN: &str = "https://cdn.discordapp.com/";
const EXPORT: &str = "Export message";
const DOWNLOAD: &str = "Download all attachments";
const COPY: &str = "Copy contents";

fn picks(app: &App, name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    app.save_to(Some(&path));
    path
}

fn taken(path: &PathBuf) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok();
    let _ = std::fs::remove_file(path);
    bytes
}

scenario!(cancelled_dialog_saves_and_loads_nothing, |app| {
    app.setting("ExportMessages").switch(true);
    app.setting("DownloadAllAttachments").switch(true);
    app.web_bytes(CDN, 200, b"bytes");
    let message = Message::new(9).file("a.png").file("b.png");
    app.action_labeled(EXPORT).press(&message);
    app.action_labeled(DOWNLOAD).press(&message);
    assert_eq!(app.proposed().len(), 2);
    assert!(app.fetched().is_empty());
    assert_eq!(app.toasts(), Vec::<String>::new());
});

scenario!(message_is_exported_where_picked, |app| {
    app.setting("ExportMessages").switch(true);
    let path = picks(app, "message.txt");
    app.action_labeled(EXPORT)
        .press(&Message::new(9).saying("hello"));
    let text = String::from_utf8(taken(&path).expect("a file")).expect("text");
    assert!(text.ends_with("someone: hello"), "{text}");
    assert!(app.proposed()[0].starts_with("message-9-"));
    assert_eq!(app.toasts().len(), 1);
});

scenario!(download_takes_media_until_every_type_is_on, |app| {
    app.setting("DownloadAllAttachments").switch(true);
    app.web_bytes(CDN, 200, b"bytes");
    let row = app.action_labeled(DOWNLOAD);
    let mixed = Message::new(9).file("CON.png").file("tool.exe");
    assert!(row.shown_on(&mixed));
    assert!(!row.shown_on(&Message::new(9)));
    assert!(!row.shown_on(&Message::new(9).file("tool.exe")));

    let path = picks(app, "one.png");
    row.press(&mixed);
    assert_eq!(taken(&path).as_deref(), Some(b"bytes".as_slice()));
    assert_eq!(app.fetched().len(), 1);

    app.setting("downloadAllFileTypes").switch(true);
    assert!(row.shown_on(&Message::new(9).file("tool.exe")));
    let path = picks(app, "all.zip");
    row.press(&mixed);
    assert!(taken(&path).is_some_and(|zip| zip.starts_with(b"PK")));
    assert_eq!(app.fetched().len(), 3);
    assert_eq!(app.proposed(), ["_CON.png", "attachments-9.zip"]);

    app.setting("downloadAllFileTypes").switch(false);
    assert!(!row.shown_on(&Message::new(9).file("tool.exe")));
});

scenario!(download_keeps_what_worked, |app| {
    app.setting("DownloadAllAttachments").switch(true);
    app.web_bytes(CDN, 200, b"bytes");
    app.web_bytes("https://cdn.discordapp.com/attachments/9/2/", 404, b"");
    let path = picks(app, "some.zip");
    app.action_labeled(DOWNLOAD)
        .press(&Message::new(9).file("a.png").file("b.png").file("c.png"));
    assert!(taken(&path).is_some_and(|zip| zip.starts_with(b"PK")));
    assert!(app.toasts()[0].ends_with("1 of 3 files is missing"));
});

scenario!(file_agreed_to_be_replaced_survives_a_failure, |app| {
    app.setting("DownloadAllAttachments").switch(true);
    let path = picks(app, "again.png");
    std::fs::write(&path, "older").expect("a file");
    let row = app.action_labeled(DOWNLOAD);
    app.web_bytes(CDN, 404, b"");
    row.press(&Message::new(9).file("a.png"));
    assert_eq!(std::fs::read(&path).expect("the old file"), b"older");
    app.web_bytes(CDN, 200, b"bytes");
    row.press(&Message::new(9).file("a.png"));
    assert_eq!(taken(&path).as_deref(), Some(b"bytes".as_slice()));
});

scenario!(failed_download_leaves_nothing, |app| {
    app.setting("DownloadAllAttachments").switch(true);
    app.web_bytes(CDN, 404, b"");
    let path = picks(app, "gone.png");
    app.action_labeled(DOWNLOAD)
        .press(&Message::new(9).file("a.png"));
    assert_eq!(taken(&path), None);
    assert_eq!(app.toasts(), ["Could not save the attachments"]);
});

scenario!(missing_save_dialog_keeps_the_rest, |app| {
    for tag in 0..64 {
        app.refuse(&format!("save-message-{tag}"));
        app.refuse(&format!("save-media-{tag}"));
    }
    for toggle in ["ExportMessages", "DownloadAllAttachments", "CopyFileContents"] {
        app.setting(toggle).switch(true);
    }
    assert!(app.stored().contains("can't ask where to save"));
    assert!(app.action_labeled(COPY).is_beside_files());
});

fn copies(app: &App, name: &str, body: &[u8]) {
    app.web_bytes(CDN, 200, body);
    app.action_labeled(COPY)
        .press_beside(&Message::new(9).file(name), 0);
}

scenario!(text_file_is_copied, |app| {
    app.setting("CopyFileContents").switch(true);
    let message = Message::new(9)
        .file("a.txt")
        .file("b.png")
        .file("big.txt")
        .sized((1 << 20) + 1);
    let button = app.action_labeled(COPY);
    assert!(button.is_beside_files());
    assert!(button.shown_beside(&message, 0));
    assert!(!button.shown_beside(&message, 1));
    assert!(!button.shown_beside(&message, 2));

    copies(app, "a.txt", b"hello");
    assert_eq!(app.copied(), ["hello"]);
    assert_eq!(app.toasts(), ["Copied"]);
});

scenario!(text_copy_stops_at_the_cap, |app| {
    app.setting("CopyFileContents").switch(true);
    copies(app, "a.txt", &vec![b'a'; 3 << 20]);
    copies(app, "a.txt", &vec![b'a'; (1 << 20) + 1]);
    assert_eq!(app.copied(), Vec::<String>::new());
    assert_eq!(app.toasts(), ["This file is larger than 1 MB"; 2]);
});

struct Quiet;

impl log::Log for Quiet {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, _record: &log::Record<'_>) {}

    fn flush(&self) {}
}

static KEPT: phoenix_runtime::console::Tee<Quiet> = phoenix_runtime::console::Tee(Quiet);

scenario!(no_copied_text_reaches_a_log_or_toast, |app| {
    log::set_logger(&KEPT).expect("the first logger");
    log::set_max_level(log::LevelFilter::Debug);
    app.setting("CopyFileContents").switch(true);
    copies(app, "secretname.txt", b"secretbytes");
    copies(app, "secretname.txt", b"secretbytes\0");
    copies(app, "secretname.txt", &b"secretbytes".repeat(1 << 18));
    assert_eq!(app.copied(), ["secretbytes"]);
    let lines = phoenix_runtime::console::lines();
    let holds = |text: &str| lines.iter().any(|line| line.text.contains(text));
    assert!(holds("copy file: copied") && holds("copy file: refused"));
    assert!(!holds("secret"));
    assert!(app.toasts().iter().all(|toast| !toast.contains("secret")));
});

scenario!(binary_file_is_not_copied, |app| {
    app.setting("CopyFileContents").switch(true);
    copies(app, "a.txt", b"MZ\0secret\xff");
    assert_eq!(app.copied(), Vec::<String>::new());
    assert_eq!(app.toasts(), ["This file is not text"]);
});

scenario!(only_cdn_urls_are_fetched, |app| {
    app.setting("CopyFileContents").switch(true);
    app.setting("DownloadAllAttachments").switch(true);
    copies(app, "a.txt", b"hello");
    let path = picks(app, "cdn.png");
    app.action_labeled(DOWNLOAD)
        .press(&Message::new(9).file("a.png"));
    let _ = taken(&path);
    assert_eq!(app.fetched().len(), 2);
    assert!(app.fetched().iter().all(|one| one.url.starts_with(CDN)));
});

fn knows(app: &App, id: u64, kind: u8, user: Option<Value>) {
    let key = format!("{id:020}");
    app.store(
        "relationships",
        &key,
        &json!({ "id": id.to_string(), "type": kind }),
    );
    if let Some(user) = user {
        app.store("users", &key, &user);
    }
}

scenario!(friends_list_comes_from_discords_own_cache, |app| {
    app.reply(Api::Relationships, 500);
    app.setting("copyFriendsList").press();
    assert_eq!(app.copied(), Vec::<String>::new(), "off means off");
    app.setting("ExportMessages").switch(true);
    app.setting("copyFriendsList").press();
    assert_eq!(app.copied(), Vec::<String>::new());

    let named = |name: &str, tag: &str| Some(json!({ "username": name, "discriminator": tag }));
    knows(app, 11, 1, named("one", "0"));
    knows(app, 12, 2, named("two", "1234"));
    knows(app, 13, 3, named("three", "0"));
    knows(app, 14, 4, named("four", "0"));
    knows(app, 15, 0, named("ignored", "0"));
    app.setting("copyFriendsList").press();
    let list = r##"{"friendsAdded":["one"],"blockedUsers":["two#1234"],"incomingFriendRequests":["three"],"outgoingFriendRequests":["four"]}"##;
    assert_eq!(app.copied(), [list]);

    knows(app, 16, 1, None);
    app.setting("copyFriendsList").press();
    assert_eq!(app.copied(), [list, list]);
    assert_eq!(
        app.toasts(),
        [
            "Turn on Export messages first",
            "Discord has no friends list on this PC right now",
            "Copied",
            "Copied, 1 without a known name left out",
        ]
    );
    assert_eq!(app.requests(), [], "Discord is never asked");
    assert!(app.fetched().is_empty());
});
