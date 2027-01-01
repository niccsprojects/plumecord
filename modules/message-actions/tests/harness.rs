use phoenix_runtime::{MenuTarget, MountSlot, Tweak};
use plugin_harness::{Action, Api, App, Event, Message, Method, Read, Received, scenario};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

const HER: u64 = 420;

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
            "Copied",
            "Copied, 1 without a known name left out",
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
        pages(),
        ["reply-page-0-1-80", "reply-page-0-1-81"].map(|name| name.parse().unwrap())
    );

    jump.press(&Message::new(60));
    assert_eq!(pages(), [], "one reply needs no pages");
    jump.press(&Message::new(50));
    app.setting("FindReply").switch(false);
    assert_eq!(pages(), []);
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

scenario!(quote_picture_shows_the_real_name_and_face, |app| {
    app.setting("Quoter").switch(true);
    app.stored_by(
        "edit-users",
        r#"{"given":{"420":{"names":["Secret"],"real":"Rita"}}}"#,
    );
    app.web_bytes(CDN, 200, b"face");
    let quoted = |avatar: &str| {
        let message = Message::new(9).by(HER).saying("hello");
        app.action_labeled("Quote Picture")
            .press(&message.looking("Secret", avatar));
    };
    quoted("a_plume0123abcd1fxa_real");
    quoted("plume0123abcd1fx0");
    let sent = app.fetched();
    let picture = |one: &&plugin_harness::Fetched| one.url.starts_with("plumecord:quote");
    let pictures = sent.iter().filter(picture).collect::<Vec<_>>();
    assert_eq!(pictures.len(), 2);
    assert!(pictures.iter().all(|one| one.body.contains("Rita")));
    assert!(sent.iter().all(|one| !one.url.contains("plume0")));
    assert!(sent.iter().all(|one| !one.body.contains("Secret")));
    assert!(sent.iter().any(|one| one.url.contains("/420/a_real.")));
    assert!(sent.iter().any(|one| one.url.contains("/embed/avatars/0.")));
});
