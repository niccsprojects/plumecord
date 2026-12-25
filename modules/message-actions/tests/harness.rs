use phoenix_runtime::{Decoration, MenuTarget, MountSlot, Tweak};
use plugin_harness::{Action, Api, App, Event, Message, Method, Read, Received, scenario};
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

const LINKS: &str = "Copy Status Link";
const COPY_MENTION: &str = "Copy User Mention";
const COLORS: &str = "Copy Profile Colors";

fn rows(app: &App) -> Vec<String> {
    let row = app.menu_row(MenuTarget::User, LINKS);
    row.rows(HER).into_iter().map(|(_, label)| label).collect()
}

fn press(app: &App, label: &str) {
    let row = app.menu_row(MenuTarget::User, LINKS);
    let (at, _) = row
        .rows(HER)
        .into_iter()
        .find(|(_, shown)| shown == label)
        .unwrap_or_else(|| panic!("no {label}"));
    row.press_row(at, HER);
}

scenario!(starts_with_nothing_held, |app| {
    assert_eq!(app.tweaks(), []);
    assert!(!app.has_menu_row(MenuTarget::User, COPY_MENTION));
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
    assert!(app.has_menu_row(MenuTarget::User, COPY_MENTION));
    assert!(
        app.stored()
            .contains("the menu of search results was not found")
    );
});

scenario!(copy_mention_copies_markup, |app| {
    app.setting("CopyUserMention").switch(true);
    app.menu_row(MenuTarget::User, COPY_MENTION).press(HER);
    assert_eq!(app.copied(), ["<@420>"]);
    assert_eq!(app.requests(), []);

    app.setting("CopyUserMention").switch(false);
    assert!(!app.has_menu_row(MenuTarget::User, COPY_MENTION));
});

scenario!(copy_user_url_copies_the_profile_link, |app| {
    app.setting("CopyUserURLs").switch(true);
    app.menu_row(MenuTarget::User, "Copy User URL").press(HER);
    assert_eq!(app.copied(), ["<https://discord.com/users/420>"]);
    assert_eq!(app.requests(), []);
});

scenario!(profile_colors_are_always_offered, |app| {
    app.setting("CopyProfileColors").switch(true);
    let row = app.menu_row(MenuTarget::User, COLORS);
    row.press(HER);
    assert_eq!(app.toasts(), ["No profile colors found!"]);
    assert_eq!(app.copied(), Vec::<String>::new());
    assert!(
        !app.menu_row(MenuTarget::User, "Copy Server Profile Colors")
            .shown_on(HER)
    );

    opens_profile(
        app,
        &json!({ "user_profile": { "theme_colors": [0x12_3456, 0xff] } }),
    );
    row.press(HER);
    assert_eq!(
        app.copied(),
        ["Primary-color #123456, Secondary-Color #0000ff"]
    );
});

scenario!(profile_colors_are_behind_the_three_dots_too, |app| {
    app.setting("CopyProfileColors").switch(true);
    let [Tweak::ProfileAction(person), Tweak::ProfileAction(server)] = app.tweaks()[..] else {
        panic!("held {:?}", app.tweaks());
    };
    assert_ne!(person, server);
    app.setting("CopyProfileColors").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(profile_colors_stay_where_profiles_take_no_rows, |app| {
    for tag in 0..64 {
        app.refuse(&format!("profile-action-{tag}"));
    }
    app.setting("CopyProfileColors").switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(app.has_menu_row(MenuTarget::User, COLORS));
});

scenario!(status_links_show_only_with_buttons, |app| {
    app.setting("CopyStatusUrls").switch(true);
    let row = app.menu_row(MenuTarget::User, LINKS);
    assert!(!row.shown_on(HER));

    watching(app, "Watch");
    assert!(row.shown_on(HER));
    assert!(!row.shown_on(HER + 1));
    assert_eq!(rows(app), ["Watch"]);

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

    press(app, "Watch");
    press(app, "Watch");
    assert_eq!(app.copied(), [LINK, LINK]);
    assert_eq!(app.requests(), [link_request()]);

    watching(app, "Watch the next one");
    press(app, "Watch the next one");
    app.elapse(Duration::from_secs(2));
    assert_eq!(app.requests().len(), 2, "a new activity has a new link");
});

scenario!(refused_status_link_is_not_asked_again, |app| {
    app.setting("CopyStatusUrls").switch(true);
    app.reply(link_request(), 404);
    watching(app, "Watch");
    press(app, "Watch");
    app.elapse(Duration::from_secs(5));
    press(app, "Watch");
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
    press(app, "Watch");
    assert_eq!(app.copied(), Vec::<String>::new());
});

const CDN: &str = "https://cdn.discordapp.com/";
const EXPORT: &str = "Export Message";
const DOWNLOAD: &str = "Download all attachments";
const COPY: &str = "Copy File Contents";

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
    row(app, DOWNLOAD).press(&message);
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
    assert_eq!(app.folders(), std::slice::from_ref(&path));

    app.setting("openFileAfterExport").switch(false);
    let path = picks(app, "message.txt");
    app.action_labeled(EXPORT)
        .press(&Message::new(9).saying("hello"));
    assert!(taken(&path).is_some());
    assert_eq!(app.folders().len(), 1);
});

scenario!(download_takes_media_until_every_type_is_on, |app| {
    app.setting("DownloadAllAttachments").switch(true);
    app.web_bytes(CDN, 200, b"bytes");
    let row = row(app, DOWNLOAD);
    let mixed = Message::new(9).file("CON.png").file("tool.exe");
    assert!(row.shown_on(&mixed));
    assert!(!row.shown_on(&Message::new(9)));
    let tool = Message::new(9).file("tool.exe");
    assert!(row.shown_on(&tool));
    row.press(&tool);
    assert!(app.toasts()[0].starts_with("Only images and videos"));
    assert!(app.proposed().is_empty());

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
    row.press(&tool);
    assert_eq!(app.proposed().len(), 2);
});

scenario!(file_agreed_to_be_replaced_survives_a_failure, |app| {
    app.setting("DownloadAllAttachments").switch(true);
    let path = picks(app, "again.png");
    std::fs::write(&path, "older").expect("a file");
    let row = row(app, DOWNLOAD);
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
    row(app, DOWNLOAD).press(&Message::new(9).file("a.png"));
    assert_eq!(taken(&path), None);
    assert_eq!(app.toasts(), ["Couldn't save the attachments"]);
});

scenario!(missing_save_dialog_keeps_the_rest, |app| {
    for tag in 0..64 {
        app.refuse(&format!("save-message-{tag}"));
        app.refuse(&format!("save-media-{tag}"));
    }
    for toggle in [
        "ExportMessages",
        "DownloadAllAttachments",
        "CopyFileContents",
    ] {
        app.setting(toggle).switch(true);
    }
    assert!(app.stored().contains("can't ask where to save"));
    assert!(app.action_labeled(COPY).is_in_files());
});

fn copies(app: &App, name: &str, body: &[u8]) {
    app.web_bytes(CDN, 200, body);
    app.action_labeled(COPY)
        .press_in_file(&Message::new(9).file(name), 0);
}

scenario!(text_file_is_copied, |app| {
    app.setting("CopyFileContents").switch(true);
    let message = Message::new(9)
        .file("a.txt")
        .file("b.png")
        .file("big.txt")
        .sized((1 << 20) + 1);
    let button = app.action_labeled(COPY);
    let sign = app.action_labeled("File too large to copy");
    assert!(button.is_in_files() && sign.is_in_files());
    let shown =
        [0, 1, 2].map(|file| [&button, &sign].map(|action| action.shown_in_file(&message, file)));
    assert_eq!(shown, [[true, false], [false, false], [false, true]]);

    copies(app, "a.txt", b"hello");
    assert_eq!(app.copied(), ["hello"]);
    assert_eq!(app.toasts(), ["Copied to clipboard!"]);
});

scenario!(copied_file_shows_a_check_mark_for_two_seconds, |app| {
    app.setting("CopyFileContents").switch(true);
    let marks = |app: &App| {
        let done = |tweak: &Tweak| matches!(tweak, Tweak::AttachmentDone(..));
        app.tweaks().iter().filter(|tweak| done(tweak)).count()
    };
    copies(app, "a.txt", b"hello");
    assert_eq!(marks(app), 1);
    app.elapse(Duration::from_millis(1_900));
    assert_eq!(marks(app), 1);
    app.elapse(Duration::from_millis(200));
    assert_eq!(marks(app), 0);

    copies(app, "a.txt", b"MZ\0");
    assert_eq!(marks(app), 0);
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

scenario!(only_cdn_urls_are_fetched, |app| {
    app.setting("CopyFileContents").switch(true);
    app.setting("DownloadAllAttachments").switch(true);
    copies(app, "a.txt", b"hello");
    let path = picks(app, "cdn.png");
    row(app, DOWNLOAD).press(&Message::new(9).file("a.png"));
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
            "Friends list copied",
            "Friends list copied, 1 without a known name left out",
        ]
    );
    assert_eq!(app.requests(), [], "Discord is never asked");
    assert!(app.fetched().is_empty());
});

const PAGE: Read = Read::Messages { channel: 1 };

fn row<'app>(app: &'app App, label: &str) -> Action<'app> {
    app.hover_button(label)
        .unwrap_or_else(|| app.action_labeled(label))
}

fn json_of(message: &Message) -> Value {
    serde_json::to_value(message).unwrap()
}

fn opens_channel(app: &App, messages: &[&Message]) -> Vec<Received> {
    loads(app, 1, messages)
}

fn loads(app: &App, channel: u64, messages: &[&Message]) -> Vec<Received> {
    let page = messages
        .iter()
        .map(|message| json_of(message))
        .collect::<Vec<_>>();
    let read: Value = app.reads(Read::Messages { channel }, &page);
    assert_eq!(
        read.as_array().map(Vec::len),
        Some(messages.len()),
        "the page keeps its length"
    );
    app.elapse(Duration::from_secs(1));
    app.took()
}

fn gone(taken: &[Received], id: u64) -> bool {
    taken.iter().any(|message| message.id() == Some(id))
}

scenario!(hidden_message_leaves_history_and_live_events, |app| {
    app.setting("HideMessages").switch(true);
    let message = Message::new(50).saying("spoiler");
    row(app, "Hide").press(&message);
    let taken = app.took();
    assert_eq!(taken.len(), 1);
    assert!(gone(&taken, 50));

    app.gateway(Event::MessageUpdate, &Message::new(50).saying("more"));
    assert!(gone(&app.took(), 50), "an edit does not bring it back");
    app.gateway(Event::MessageUpdate, &Message::new(51).saying("other"));
    assert!(!gone(&app.took(), 50));

    let taken = opens_channel(app, &[&Message::new(52), &message]);
    assert!(gone(&taken, 50));
    assert!(!gone(&taken, 52));
});

scenario!(what_one_account_hides_stays_for_another, |app| {
    app.setting("HideMessages").switch(true);
    app.setting("HideMedia").switch(true);
    app.events_of(0);
    let _ = app.took();
    row(app, "Hide").press(&Message::new(50));
    row(app, "Hide Media").press(&Message::new(60).file("cat.png"));

    app.events_of(1);
    assert!(app.took().is_empty(), "the other account hid nothing");
    app.events_of(0);
    let taken = app.took();
    assert!(gone(&taken, 50) && gone(&taken, 60));
});

scenario!(hidden_messages_come_back_with_a_restart, |app| {
    app.setting("HideMessages").switch(true);
    row(app, "Hide").press(&Message::new(50));
    assert_eq!(app.toasts(), Vec::<String>::new());
    assert!(gone(&app.took(), 50));
    app.restart();
    assert!(!gone(&opens_channel(app, &[&Message::new(50)]), 50));
    app.setting("showHidden").press();
    assert_eq!(app.toasts(), ["No hidden messages"]);
});

scenario!(hidden_ids_survive_a_restart_when_asked_to, |app| {
    app.setting("HideMessages").switch(true);
    row(app, "Hide").press(&Message::new(50));
    app.setting("keepHidden").switch(true);
    row(app, "Hide").press(&Message::new(51));
    app.restart();
    let taken = opens_channel(app, &[&Message::new(50), &Message::new(51)]);
    assert!(gone(&taken, 50) && gone(&taken, 51));

    app.setting("keepHidden").switch(false);
    app.restart();
    assert!(!gone(&opens_channel(app, &[&Message::new(50)]), 50));
});

scenario!(hide_sits_under_copy_text, |app| {
    app.setting("HideMessages").switch(true);
    let places = app
        .tweaks()
        .into_iter()
        .filter(|held| matches!(held, Tweak::PlaceRow(tag, _) if *tag == HIDE_ROW))
        .collect::<Vec<_>>();
    assert_eq!(places, [format!("place-row-{HIDE_ROW}-after-copy-text").parse().unwrap()]);
});

scenario!(shown_message_comes_back_whole, |app| {
    app.setting("HideMessages").switch(true);
    let open = app.dm().open().id();
    let message = Message::new(50)
        .in_channel(open)
        .saying("https://example.com/a")
        .file("cat.png")
        .video("https://www.youtube.com/watch?v=x", "A video");
    loads(app, open, &[&message]);
    row(app, "Hide").press(&message);
    let _ = app.took();

    app.setting("showHidden").press();
    let taken = app.took();
    assert_eq!(taken[0].id(), Some(50));
    assert_eq!(taken[0].content(), "https://example.com/a");
    assert_eq!(taken[0].files(), ["cat.png"]);
    assert_eq!(taken[0].embeds(), [json_of(&message)["embeds"][0].clone()]);
    assert_eq!(app.toasts(), Vec::<String>::new());

    assert!(
        !gone(&loads(app, open, &[&message]), 50),
        "nothing hides it"
    );
    app.setting("showHidden").press();
    assert_eq!(app.toasts().last().unwrap(), "No hidden messages");
});

scenario!(message_of_another_channel_waits_for_it_to_load, |app| {
    app.setting("HideMessages").switch(true);
    let _ = app.dm().open();
    let message = Message::new(50);
    row(app, "Hide").press(&message);
    let _ = app.took();
    app.setting("showHidden").press();
    assert!(
        app.took().is_empty(),
        "nothing is put into a channel that is not open"
    );
    assert!(
        app.toasts()
            .last()
            .unwrap()
            .contains("as you open their channels")
    );
    assert!(!gone(&opens_channel(app, &[&message]), 50));
});

fn around(channel: u64, id: u64) -> Api {
    Api::Other {
        method: Method::Get,
        path: format!("/channels/{channel}/messages?around={id}&limit=1"),
    }
}

scenario!(message_hidden_before_a_restart_is_loaded_again, |app| {
    app.setting("HideMessages").switch(true);
    app.setting("keepHidden").switch(true);
    let chat = app.dm();
    let open = chat.open().id();
    let message = Message::new(50).in_channel(open).saying("spoiler");
    row(app, "Hide").press(&message);
    app.restart();
    let _ = chat.open();
    let _ = app.took();
    app.answer(around(open, 50), 200, &json!([json_of(&message)]));

    app.setting("showHidden").press();
    app.elapse(Duration::from_secs(3));

    let taken = app.took();
    assert_eq!(taken[0].id(), Some(50));
    assert_eq!(taken[0].content(), "spoiler");
    assert_eq!(app.requests().len(), 1, "one request for one message");
    app.elapse(Duration::from_secs(10));
    assert_eq!(app.requests().len(), 1);
});

scenario!(deleted_message_is_not_brought_back, |app| {
    app.setting("HideMessages").switch(true);
    let message = Message::new(50);
    row(app, "Hide").press(&message);
    app.gateway(Event::MessageDelete, &message);
    let _ = app.took();
    app.setting("showHidden").press();
    assert!(app.took().is_empty());
});

scenario!(message_logger_still_sees_a_hidden_message, |app| {
    app.setting("HideMessages").switch(true);
    app.setting("HideMedia").switch(true);
    let message = Message::new(50).saying("kept").file("cat.png");
    row(app, "Hide Media").press(&message);
    row(app, "Hide").press(&message);
    let _ = app.took();
    for event in [Event::MessageUpdate, Event::MessageDelete] {
        let seen = app
            .receive(event, &message)
            .expect("the event reaches everyone after us");
        assert_eq!(seen.id(), Some(50));
        if matches!(event, Event::MessageUpdate) {
            assert_eq!(
                seen.files(),
                ["cat.png"],
                "nothing is taken off the event itself"
            );
        }
    }
    let read: Value = app.reads(PAGE, &json!([json_of(&message)]));
    assert_eq!(read, json!([json_of(&message)]), "history passes untouched");
});

scenario!(media_comes_back_when_shown_again, |app| {
    app.setting("HideMedia").switch(true);
    let message = Message::new(60)
        .saying("look")
        .file("cat.png")
        .video("https://www.youtube.com/watch?v=x", "A video");
    opens_channel(app, &[&message]);
    assert!(!row(app, "Hide Media").shown_on(&Message::new(61).saying("text")));
    assert!(!row(app, "Hide Media").shown_on(&Message::new(61).file("me.png").by(app.me())));
    assert!(row(app, "Hide Media").shown_on(&message));
    assert!(!row(app, "Show Media").shown_on(&message));

    row(app, "Hide Media").press(&message);
    let hidden = app.edited().expect("the media goes");
    assert!(hidden.files().is_empty() && hidden.embeds().is_empty());
    assert!(!app.decorations(Decoration::MessageContentMarkup, 60).is_empty());
    assert!(!row(app, "Hide Media").shown_on(&message));
    assert!(row(app, "Show Media").shown_on(&message));

    let taken = opens_channel(app, &[&message]);
    assert!(
        gone(&taken, 60),
        "it stays hidden when the channel loads again"
    );
    app.gateway(Event::MessageUpdate, &message);
    let again = app.edited().expect("an edit does not bring it back");
    assert!(again.files().is_empty() && again.embeds().is_empty());

    row(app, "Show Media").press(&message);
    let shown = app.edited().expect("the media is back");
    assert_eq!(shown.files(), ["cat.png"]);
    assert_eq!(shown.embeds(), [json_of(&message)["embeds"][0].clone()]);
    assert!(app.decorations(Decoration::MessageContentMarkup, 60).is_empty());
    assert!(!gone(&opens_channel(app, &[&message]), 60));
});

scenario!(export_has_the_media_that_is_hidden, |app| {
    app.setting("HideMedia").switch(true);
    app.setting("ExportMessages").switch(true);
    let message = Message::new(60)
        .saying("look")
        .file("cat.png")
        .video("https://www.youtube.com/watch?v=x", "A video");
    row(app, "Hide Media").press(&message);
    assert!(app.edited().expect("the media goes").files().is_empty());

    let path = picks(app, "hidden.txt");
    app.action_labeled(EXPORT)
        .press(&Message::new(60).saying("look"));
    let text = String::from_utf8(taken(&path).expect("a file")).expect("text");
    assert!(text.contains("look") && text.contains("cat.png") && text.contains("A video"));
    assert!(app.edited().is_none(), "it stays hidden in Discord");

    let path = picks(app, "other.txt");
    app.action_labeled(EXPORT)
        .press(&Message::new(61).saying("bare"));
    let text = String::from_utf8(taken(&path).expect("a file")).expect("text");
    assert!(!text.contains("cat.png"));
});

scenario!(turning_hide_media_off_gives_everything_back, |app| {
    app.setting("HideMedia").switch(true);
    let message = Message::new(60).file("cat.png");
    row(app, "Hide Media").press(&message);
    app.restart();
    let _ = app.took();
    app.setting("HideMedia").switch(false);
    assert_eq!(app.edited().expect("the file is back").files(), ["cat.png"]);
    app.setting("HideMedia").switch(true);
    assert!(app.edited().expect("and hidden again").files().is_empty());
});

const LOGGER: &str = "message-logger";

fn comes_back_deleted(app: &App, toggles: [(&str, &'static str); 2], hide: &str) -> Vec<Received> {
    let server = app.server();
    let channel = server.channel().open().id();
    let at = |id| Message::new(id).in_server(server).in_channel(channel);
    let message = at(50).saying("spoiler").file("cat.png");
    app.cache(&message);
    for (plugin, toggle) in toggles {
        app.setting_of(plugin, toggle).switch(true);
    }
    app.gateway(Event::MessageCreate, &message);
    row(app, hide).press(&message);
    let _ = app.took();
    assert!(
        app.receive(Event::MessageDelete, &message).is_none(),
        "the logger keeps it"
    );
    let _ = app.took();

    let page = json!([json_of(&at(60)), json_of(&at(40))]);
    let read: Vec<Value> = app.reads(Read::Messages { channel }, &page);
    let ids = read
        .iter()
        .map(|message| &message["id"])
        .collect::<Vec<_>>();
    assert_eq!(ids, ["60", "50", "40"], "the logger puts it back");
    app.elapse(Duration::from_secs(1));
    app.took()
}

const ACTIONS: &str = "message-actions";
const LOGS: (&str, &str) = (LOGGER, "MessageLogger");

scenario!(hidden_message_stays_hidden_when_deleted_logger_first, beside: LOGGER, |app| {
    let taken = comes_back_deleted(app, [LOGS, (ACTIONS, "HideMessages")], "Hide");
    assert!(gone(&taken, 50));
});

scenario!(hidden_message_stays_hidden_when_deleted_logger_last, beside: LOGGER, |app| {
    let taken = comes_back_deleted(app, [(ACTIONS, "HideMessages"), LOGS], "Hide");
    assert!(gone(&taken, 50));
});

scenario!(hidden_media_stays_hidden_when_deleted_logger_first, beside: LOGGER, |app| {
    let taken = comes_back_deleted(app, [LOGS, (ACTIONS, "HideMedia")], "Hide Media");
    assert!(gone(&taken, 50) && taken.iter().all(|message| message.files().is_empty()));
});

scenario!(hidden_media_stays_hidden_when_deleted_logger_last, beside: LOGGER, |app| {
    let taken = comes_back_deleted(app, [(ACTIONS, "HideMedia"), LOGS], "Hide Media");
    assert!(gone(&taken, 50) && taken.iter().all(|message| message.files().is_empty()));
});

scenario!(
    what_returns_after_a_delete_or_an_edit_is_hidden_again,
    |app| {
        app.setting("HideMessages").switch(true);
        app.setting("HideMedia").switch(true);
        let message = Message::new(50);
        let media = Message::new(60).file("cat.png");
        row(app, "Hide").press(&message);
        row(app, "Hide Media").press(&media);

        app.gateway(Event::MessageUpdate, &Message::new(60));
        let _ = app.took();
        app.elapse(Duration::from_millis(600));
        let taken = app.took();
        assert!(
            gone(&taken, 60),
            "a file removed by an edit can be put back"
        );
        assert!(taken.iter().all(|message| message.files().is_empty()));

        for (id, deleted) in [(50, &message), (60, &media)] {
            app.gateway(Event::MessageDelete, deleted);
            let _ = app.took();
            app.elapse(Duration::from_secs(1));
            assert!(gone(&app.took(), id), "a missed delete can be put back");
        }
    }
);

scenario!(nothing_is_sent_to_discord, |app| {
    app.setting("HideMessages").switch(true);
    app.setting("HideMedia").switch(true);
    let message = Message::new(50).file("cat.png");
    row(app, "Hide Media").press(&message);
    row(app, "Show Media").press(&message);
    row(app, "Hide").press(&message);
    app.setting("showHidden").press();
    opens_channel(app, &[&message]);
    assert_eq!(app.requests(), []);
});

fn replying(id: u64, to: u64) -> Value {
    let mut reply = json_of(&Message::new(id).saying("yes"));
    reply["message_reference"] = json!({ "message_id": to.to_string(), "channel_id": "1" });
    reply["referenced_message"] = json_of(&Message::new(to));
    reply["type"] = json!(19);
    reply
}

scenario!(jump_button_hides_without_replies, |app| {
    app.setting("FindReply").switch(true);
    assert!(app.tweaks().contains(&Tweak::JumpLinks));
    let question = Message::new(50);
    let jump = row(app, "Jump to Reply");
    assert!(!jump.shown_on(&question));

    app.event("MESSAGE_CREATE", &replying(80, 50));
    let _: Value = app.reads(PAGE, &json!([replying(70, 50), replying(60, 51)]));
    app.elapse(Duration::from_millis(1));
    assert!(jump.shown_on(&question));
    jump.press(&question);
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/1/70"]);

    app.gateway(Event::MessageDelete, &Message::new(70));
    jump.press(&question);
    assert_eq!(
        app.opened().last().map(String::as_str),
        Some("https://discord.com/channels/@me/1/80")
    );
    assert_eq!(app.requests(), []);

    app.setting("hideButtonIfNoReply").switch(false);
    assert!(jump.shown_on(&Message::new(90)));
    jump.press(&Message::new(90));
    assert_eq!(app.toasts().last().unwrap(), "Couldn't find a reply.");
});

scenario!(replies_on_screen_are_found_right_after_turning_it_on, |app| {
    let channel = app.server().channel().open().id();
    let reply = |id: u64, channel: u64| {
        let mut reply = replying(id, 50);
        reply["channel_id"] = json!(channel.to_string());
        app.store("messages", &format!("{channel:020}:{id:020}"), &reply);
    };
    reply(80, channel);
    reply(81, channel + 1);

    app.setting("FindReply").switch(true);

    let question = Message::new(50).in_channel(channel);
    let jump = row(app, "Jump to Reply");
    assert!(jump.shown_on(&question));
    assert!(!jump.shown_on(&Message::new(50).in_channel(channel + 1)));
    assert_eq!(app.requests(), []);
});

scenario!(busy_channels_do_not_push_out_the_replies_of_a_quiet_one, |app| {
    app.setting("FindReply").switch(true);
    let jump = row(app, "Jump to Reply");
    let _: Value = app.reads(PAGE, &json!([replying(70, 50)]));
    app.elapse(Duration::from_millis(1));
    for page in 0..41 {
        let messages = (0..100)
            .map(|at| json_of(&Message::new(1_000 + page * 100 + at).in_channel(2)))
            .collect::<Vec<_>>();
        let _: Value = app.reads(Read::Messages { channel: 2 }, &json!(messages));
        app.elapse(Duration::from_millis(1));
    }
    let _: Value = app.reads(PAGE, &json!([replying(71, 51)]));
    app.elapse(Duration::from_millis(1));

    assert!(jump.shown_on(&Message::new(51)), "the page that just came");
});

scenario!(several_replies_get_pages, |app| {
    app.setting("FindReply").switch(true);
    let pages = || {
        app.tweaks()
            .into_iter()
            .filter(|held| matches!(held, Tweak::ReplyPage(_)))
            .collect::<Vec<_>>()
    };
    let jump = row(app, "Jump to Reply");
    for (id, to) in [(80, 50), (81, 50), (82, 60)] {
        app.event("MESSAGE_CREATE", &replying(id, to));
    }

    jump.press(&Message::new(50));
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/1/80"]);
    assert_eq!(
        app.toasts(),
        ["Use the bottom panel to navigate between replies."]
    );
    assert_eq!(
        pages(),
        ["reply-page-0-1-80", "reply-page-0-1-81"].map(|name| name.parse().unwrap())
    );

    jump.press(&Message::new(60));
    assert_eq!(pages(), [], "one reply needs no pages");
    jump.press(&Message::new(50));
    app.setting("FindReply").switch(false);
    assert_eq!(pages(), []);
});

scenario!(only_a_reply_counts_as_one, |app| {
    app.setting("FindReply").switch(true);
    let jump = row(app, "Jump to Reply");
    for (id, kind) in [(80, 6), (81, 0), (82, 21)] {
        let mut notice = replying(id, 50);
        notice["type"] = json!(kind);
        app.event("MESSAGE_CREATE", &notice);
        assert!(!jump.shown_on(&Message::new(50)), "type {kind}");
    }
    app.event("MESSAGE_CREATE", &replying(83, 50));
    assert!(jump.shown_on(&Message::new(50)));
});

scenario!(find_reply_is_unavailable_without_the_jump, |app| {
    app.refuse("jump-links");
    app.setting("FindReply").switch(true);
    assert!(app.stored().contains("can't jump to a message"));
});

const UNFURL: &str = "/unfurler/embed-urls";

fn unfurl() -> Api {
    Api::Other {
        method: Method::Post,
        path: UNFURL.to_owned(),
    }
}

fn preview(url: &str) -> Value {
    json!({ "type": "article", "url": url, "title": "A page", "thumbnail": {
        "url": "https://example.com/a.png",
        "proxy_url": "https://images-ext-1.discordapp.net/external/x/a.png",
    } })
}

scenario!(unfurl_adds_the_embed_locally, |app| {
    app.setting("ShowMessageEmbeds").switch(true);
    app.answer(
        unfurl(),
        200,
        &json!({ "embeds": [preview("https://example.com/a")] }),
    );
    let message = Message::new(50).saying("see https://example.com/a");
    let show = row(app, "Show Embed");
    assert!(!show.shown_on(&Message::new(51).saying("no link")));
    assert!(show.shown_on(&message));
    assert_eq!(app.requests(), [], "a menu asks nothing");

    show.press(&message);
    let edited = app.edited().expect("the message gets its preview");
    assert_eq!(edited.id(), Some(50));
    assert_eq!(edited.embeds(), [preview("https://example.com/a")]);
    assert_eq!(app.requests(), [unfurl()]);
});

scenario!(a_message_full_of_embeds_offers_no_more, |app| {
    app.setting("ShowMessageEmbeds").switch(true);
    let shown = |count: u64| {
        let message = (0..count).fold(
            Message::new(50).saying("see https://example.com/a"),
            |message, at| message.preview(&format!("https://other.example/{at}")),
        );
        row(app, "Show Embed").shown_on(&message)
    };
    assert!(shown(9));
    assert!(!shown(10));
});

scenario!(unfurl_is_one_request_per_press, |app| {
    app.setting("ShowMessageEmbeds").switch(true);
    app.answer(
        unfurl(),
        200,
        &json!({ "embeds": [preview("https://b.example/")] }),
    );
    let message = Message::new(50).saying("https://a.example/ https://b.example/");
    row(app, "Show Embed").press(&message);
    assert_eq!(app.requests(), [], "no link picked");

    app.pick(1);
    row(app, "Show Embed").press(&message);
    app.elapse(Duration::from_secs(30));
    assert_eq!(app.requests().len(), 1);
    app.gateway(Event::MessageCreate, &message);
    opens_channel(app, &[&message]);
    assert_eq!(app.requests().len(), 1, "nothing is asked by itself");
});

scenario!(unfurl_waits_when_discord_says_so, |app| {
    app.setting("ShowMessageEmbeds").switch(true);
    app.answer(unfurl(), 429, &json!({ "retry_after": 60.0 }));
    let message = Message::new(50).saying("https://a.example/");
    row(app, "Show Embed").press(&message);
    row(app, "Show Embed").press(&message);
    assert_eq!(app.requests().len(), 1);
    assert_eq!(app.toasts().len(), 2);
    assert!(app.edited().is_none());
});

scenario!(show_embed_takes_the_clicked_link, |app| {
    app.setting("ShowMessageEmbeds").switch(true);
    app.answer(
        unfurl(),
        200,
        &json!({ "embeds": [preview("https://b.example/")] }),
    );
    let on = |url: &str, is_image| {
        Message::new(50)
            .saying("https://a.example/ https://b.example/")
            .clicked(url, is_image)
    };
    let show = row(app, "Show Embed");
    assert_eq!(show.place(), "before-link".parse().ok());
    assert!(!show.shown_on(&on("https://b.example/a.png", true)));

    show.press(&on("https://b.example/", false));
    let edited = app.edited().expect("the message gets its preview");
    assert_eq!(edited.embeds(), [preview("https://b.example/")]);
});

scenario!(remove_embed_takes_off_the_clicked_links_preview, |app| {
    app.setting("ShowMessageEmbeds").switch(true);
    let message = || {
        Message::new(50)
            .saying("https://x.com/a https://b.example/")
            .preview("https://twitter.com/a")
            .preview("https://b.example/")
    };
    let remove = row(app, "Remove Embed");
    assert!(!remove.shown_on(&message()));
    assert!(!remove.shown_on(&message().clicked("https://c.example/", false)));

    let on = message().clicked("https://x.com/a", false);
    assert!(remove.shown_on(&on) && !row(app, "Show Embed").shown_on(&on));
    remove.press(&on);
    let edited = app.edited().expect("the message loses its preview");
    assert_eq!(edited.embeds(), [json!({ "url": "https://b.example/" })]);
    assert_eq!(app.requests(), []);
});

const MENTION: u32 = 30;
const HIDE_ROW: u32 = 13;

scenario!(mention_button_types_the_mention, |app| {
    assert!(app.hover_button("Quick Mention").is_none());
    app.setting("QuickMention").switch(true);
    assert_eq!(
        app.tweaks(),
        [Tweak::HoverAction(MENTION), Tweak::HoverToReply(MENTION)]
    );

    let button = app.hover_button("Quick Mention").unwrap();
    let hers = Message::new(900).by(HER);
    assert!(button.shown_on(&hers));
    button.press(&hers);
    assert_eq!(app.inserted(), ["<@420> "]);

    app.setting("QuickMention").switch(false);
    assert!(app.hover_button("Quick Mention").is_none());
    assert_eq!(app.tweaks(), []);
});

scenario!(pin_switch_follows_the_toggle, |app| {
    app.setting("BypassPinPrompt").switch(true);
    assert_eq!(app.tweaks(), [Tweak::SkipPinConfirm]);
    app.setting("BypassPinPrompt").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(all_buttons_follow_the_toggle, |app| {
    app.setting("ShowAllMessageButtons").switch(true);
    assert_eq!(app.tweaks(), [Tweak::ShowAllMessageButtons]);
    app.setting("ShowAllMessageButtons").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(missing_pin_and_bar_say_so_and_keep_the_rest, |app| {
    app.refuse("skip-pin-confirm");
    app.refuse("show-all-message-buttons");
    app.setting("BypassPinPrompt").switch(true);
    app.setting("ShowAllMessageButtons").switch(true);
    app.setting("QuickReply").switch(true);
    assert_eq!(app.tweaks(), [Tweak::QuickReply]);
    assert!(app.stored().contains("pinning was not found"));
    assert!(
        app.stored()
            .contains("the buttons over messages were not found")
    );
});

scenario!(quick_reply_pings_unless_told_not_to, |app| {
    app.setting("shouldMention").pick("off");
    assert_eq!(app.tweaks(), [], "the setting alone holds nothing");
    app.setting("QuickReply").switch(true);
    assert_eq!(app.tweaks(), [Tweak::QuickReply, Tweak::QuickReplyNoPing]);
    app.setting("shouldMention").pick("on");
    assert_eq!(app.tweaks(), [Tweak::QuickReply, Tweak::QuickReplyPing]);
    app.setting("shouldMention").pick("default");
    assert_eq!(app.tweaks(), [Tweak::QuickReply]);
    app.setting("QuickReply").switch(false);
    assert_eq!(app.tweaks(), []);
    assert_eq!(app.requests(), []);
});

fn bar_buttons(app: &App) -> Vec<Tweak> {
    app.tweaks()
        .into_iter()
        .filter(|held| matches!(held, Tweak::HoverAction(_)))
        .collect()
}

scenario!(buttons_over_messages_keep_one_order, |app| {
    let mut toggles = [
        "HideMessages",
        "HideMedia",
        "FindReply",
        "QuickMention",
        "DownloadAllAttachments",
    ];
    let message = Message::new(50).by(HER).file("cat.png");
    for _ in 0..2 {
        for toggle in toggles {
            app.setting(toggle).switch(true);
        }
        app.event("MESSAGE_CREATE", &replying(80, 50));
        assert_eq!(
            app.hover_bar(&message),
            [
                "Hide",
                "Hide Media",
                "Jump to Reply",
                "Quick Mention",
                DOWNLOAD
            ]
        );
        assert_eq!(
            app.hover_bar(&Message::new(51).file("tool.exe")),
            ["Hide", "Hide Media", "Quick Mention", DOWNLOAD]
        );
        assert_eq!(
            app.hover_bar(&Message::new(51)),
            ["Hide", "Quick Mention"]
        );
        for toggle in toggles {
            app.setting(toggle).switch(false);
        }
        assert!(app.hover_bar(&message).is_empty());
        assert_eq!(bar_buttons(app), []);
        toggles.reverse();
    }
});

scenario!(each_button_over_a_message_does_its_own_thing, |app| {
    for toggle in [
        "DownloadAllAttachments",
        "QuickMention",
        "FindReply",
        "HideMedia",
        "HideMessages",
    ] {
        app.setting(toggle).switch(true);
    }
    app.event("MESSAGE_CREATE", &replying(80, 50));
    let message = Message::new(50).by(HER).file("cat.png");
    let press = |label: &str| app.hover_button(label).expect(label).press(&message);

    press("Quick Mention");
    assert_eq!(app.inserted(), ["<@420> "]);
    assert!(app.opened().is_empty() && app.edited().is_none());

    app.web_bytes(CDN, 200, b"bytes");
    let path = picks(app, "bar.png");
    press(DOWNLOAD);
    assert_eq!(taken(&path).as_deref(), Some(b"bytes".as_slice()));
    assert!(app.opened().is_empty() && app.edited().is_none());

    press("Jump to Reply");
    assert_eq!(app.opened(), ["https://discord.com/channels/@me/1/80"]);

    press("Hide Media");
    assert!(app.edited().expect("the media goes").files().is_empty());
    assert_eq!(
        app.hover_bar(&message),
        [
            "Hide",
            "Show Media",
            "Jump to Reply",
            "Quick Mention",
            DOWNLOAD
        ],
        "Show Media takes the place of Hide Media"
    );
    press("Show Media");
    assert_eq!(
        app.edited().expect("the media is back").files(),
        ["cat.png"]
    );

    press("Hide");
    assert!(gone(&app.took(), 50));
    assert_eq!(app.inserted().len(), 1);
    assert_eq!(app.requests(), []);
});

scenario!(without_the_bar_every_button_is_in_the_menu, |app| {
    for tag in 0..64 {
        app.refuse(&format!("hover-action-{tag}"));
    }
    for toggle in [
        "DownloadAllAttachments",
        "QuickMention",
        "FindReply",
        "HideMedia",
        "HideMessages",
    ] {
        app.setting(toggle).switch(true);
    }
    assert!(app.hover_bar(&Message::new(50).file("cat.png")).is_empty());
    for label in [
        DOWNLOAD,
        "Quick Mention",
        "Jump to Reply",
        "Hide Media",
        "Show Media",
        "Hide",
    ] {
        assert_eq!(app.action_labeled(label).label(), label);
    }
});

fn hidden_dms(app: &App) -> Vec<Tweak> {
    app.tweaks()
        .into_iter()
        .filter(|held| matches!(held, Tweak::HiddenDm(_)))
        .collect()
}

fn dm_rows(app: &App, user: u64) -> Vec<&'static str> {
    ["Hide DM", "Unhide DM", "Show Hidden DMs", "Hide Hidden DMs"]
        .into_iter()
        .filter(|label| app.menu_row(MenuTarget::User, label).shown_on(user))
        .collect()
}

scenario!(a_dm_is_hidden_until_it_is_asked_for, |app| {
    app.setting("HideMessages").switch(true);
    let place = "before-close-dm-only".parse().unwrap();
    let row = |label| app.menu_row(MenuTarget::User, label);
    let eye = || app.button(MountSlot::DmHeading);
    assert_eq!(row("Hide DM").place(), Some(place));
    assert_eq!(eye().label(), "No Hidden DMs");
    eye().press();
    assert_eq!(eye().label(), "No Hidden DMs");
    let (ada, bob) = (app.user(), app.user());
    let dm = app.dm_with(ada).id();
    let other = app.dm_with(bob).id();
    assert_eq!(dm_rows(app, ada.id()), ["Hide DM"]);
    row("Hide DM").press(ada.id());
    row("Hide DM").press(bob.id());
    assert_eq!(hidden_dms(app), [Tweak::HiddenDm(dm), Tweak::HiddenDm(other)]);
    assert_eq!(eye().label(), "Show Hidden DMs");

    eye().press();
    assert_eq!(hidden_dms(app), []);
    assert_eq!(eye().label(), "Hide Hidden DMs");
    assert_eq!(dm_rows(app, ada.id()), ["Unhide DM"]);
    row("Unhide DM").press(ada.id());
    eye().press();
    assert_eq!(hidden_dms(app), [Tweak::HiddenDm(other)]);
    assert_eq!(app.toasts(), Vec::<String>::new());

    app.setting("showHiddenDms").press();
    assert_eq!(hidden_dms(app), []);
    row("Unhide DM").press(bob.id());
    assert_eq!(eye().label(), "No Hidden DMs");
    app.setting("showHiddenDms").press();
    assert_eq!(
        app.toasts(),
        ["Hidden DMs show in the list", "No hidden DMs"]
    );
    row("Hide DM").press(app.user().id());
    assert_eq!(app.toasts().last().unwrap(), "Couldn't hide the DM");
    assert_eq!(hidden_dms(app), []);
    assert_eq!(app.requests(), []);
});

scenario!(without_the_eye_the_menu_shows_hidden_dms, |app| {
    app.refuse("dm-heading");
    app.setting("HideMessages").switch(true);
    let row = |label| app.menu_row(MenuTarget::User, label);
    let ada = app.user();
    let dm = app.dm_with(ada).id();
    row("Hide DM").press(ada.id());
    assert_eq!(dm_rows(app, ada.id()), ["Unhide DM", "Show Hidden DMs"]);
    row("Show Hidden DMs").press(ada.id());
    assert_eq!(hidden_dms(app), []);
    assert_eq!(dm_rows(app, ada.id()), ["Unhide DM", "Hide Hidden DMs"]);
    row("Hide Hidden DMs").press(ada.id());
    assert_eq!(hidden_dms(app), [Tweak::HiddenDm(dm)]);
});

scenario!(hidden_dms_stay_hidden_after_a_restart_when_asked, |app| {
    app.setting("HideMessages").switch(true);
    let ada = app.user();
    let dm = app.dm_with(ada).id();
    app.menu_row(MenuTarget::User, "Hide DM").press(ada.id());
    app.restart();
    assert_eq!(hidden_dms(app), [], "gone with the session");

    app.menu_row(MenuTarget::User, "Hide DM").press(ada.id());
    app.setting("keepHidden").switch(true);
    app.restart();
    assert_eq!(hidden_dms(app), [Tweak::HiddenDm(dm)]);
    app.setting("HideMessages").switch(false);
    assert_eq!(hidden_dms(app), []);
    app.setting("HideMessages").switch(true);
    assert_eq!(hidden_dms(app), [Tweak::HiddenDm(dm)]);
});
