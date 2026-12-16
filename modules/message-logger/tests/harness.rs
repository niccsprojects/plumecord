use std::time::Duration;

use phoenix_runtime::{Decoration, MountSlot, Rendered};
use plugin_harness::{App, Event, Message, scenario};

const RED: u32 = 0xFFF2_3F43;
const SAVE_WAIT: Duration = Duration::from_secs(16);

fn drawn(app: &App, id: u64) -> Vec<Rendered> {
    [Decoration::MessageContentMarkup, Decoration::MessageContent]
        .into_iter()
        .flat_map(|spot| app.decorations(spot, id))
        .collect()
}

fn shows_deleted(app: &App, id: u64) -> bool {
    let tinted = drawn(app, id)
        .iter()
        .any(|rendered| rendered.tint == Some(RED) && rendered.text().is_empty());
    let marked = app
        .decorations(Decoration::MessageHeader, id)
        .iter()
        .any(|rendered| rendered.tint.is_none() && rendered.text().starts_with("deleted "));
    tinted && marked
}

fn history(app: &App, id: u64) -> Vec<String> {
    drawn(app, id)
        .iter()
        .filter(|rendered| rendered.tint.is_none())
        .map(Rendered::text)
        .collect()
}

scenario!(deleted_message_stays_in_red, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    app.gateway(Event::MessageCreate, &message);

    assert!(app.receive(Event::MessageDelete, &message).is_none());

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(edit_keeps_the_earlier_text, |app| {
    app.setting("MessageLogger").switch(true);
    app.gateway(Event::MessageCreate, &Message::new(900).saying("first"));

    let shown = app
        .receive(Event::MessageUpdate, &Message::new(900).saying("second"))
        .expect("Discord takes the edit");

    assert_eq!(shown.content(), "second");
    let versions = history(app, 900);
    assert!(
        versions
            .iter()
            .any(|text| text.starts_with("first (edited ")),
        "{versions:?}"
    );
    assert!(!shows_deleted(app, 900));
});

scenario!(removed_attachment_keeps_its_name, |app| {
    app.setting("MessageLogger").switch(true);
    let both = Message::new(900)
        .saying("photos")
        .file("beach.png")
        .file("hotel.png");
    app.gateway(Event::MessageCreate, &both);

    app.gateway(
        Event::MessageUpdate,
        &Message::new(900).saying("photos").file("beach.png"),
    );

    let versions = history(app, 900);
    assert!(
        versions
            .iter()
            .any(|text| text.starts_with("Removed hotel.png · ")),
        "{versions:?}"
    );
});

scenario!(toggle_off_lets_deletes_through, |app| {
    app.setting("MessageLogger").switch(true);
    app.setting("MessageLogger").switch(false);
    let message = Message::new(900).saying("gone for good");
    app.gateway(Event::MessageCreate, &message);

    assert!(app.receive(Event::MessageDelete, &message).is_some());

    assert_eq!(drawn(app, 900), []);
});

fn edit_logged(app: &App, id: u64) -> Message {
    let message = Message::new(id).saying("first");
    app.gateway(Event::MessageCreate, &message);
    app.gateway(Event::MessageUpdate, &Message::new(id).saying("second"));
    assert!(!history(app, id).is_empty());
    message
}

scenario!(remove_history_row_is_hidden_on_a_plain_message, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("nothing happened");
    app.gateway(Event::MessageCreate, &message);

    assert!(!app.action_labeled(REMOVE_HISTORY).shown_on(&message));
});

scenario!(remove_history_lets_only_that_delete_through, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    let other = Message::new(901).saying("lunch at noon");
    for kept in [&message, &other] {
        app.gateway(Event::MessageCreate, kept);
        assert!(app.receive(Event::MessageDelete, kept).is_none());
    }
    let row = app.action_labeled(REMOVE_HISTORY);
    assert!(row.shown_on(&message));

    row.press(&message);

    assert!(app.edited().is_some(), "the delete never reached Discord");
    assert!(!shows_deleted(app, 900), "{:?}", drawn(app, 900));
    assert!(!row.shown_on(&message));
    assert!(shows_deleted(app, 901), "{:?}", drawn(app, 901));
    assert!(row.shown_on(&other));
});

scenario!(remove_history_drops_only_that_messages_edits, |app| {
    app.setting("MessageLogger").switch(true);
    let message = edit_logged(app, 900);
    let other = edit_logged(app, 901);
    let row = app.action_labeled(REMOVE_HISTORY);
    assert!(row.shown_on(&message));

    row.press(&message);

    assert_eq!(history(app, 900), Vec::<String>::new());
    assert!(!shows_deleted(app, 900));
    assert!(!row.shown_on(&message));
    assert!(!history(app, 901).is_empty());
    assert!(row.shown_on(&other));
});

scenario!(remove_history_is_gone_after_a_restart, |app| {
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900);
    delete_logged(app, &message);
    let server = app.server();
    let other = Message::new(901)
        .in_server(server)
        .in_channel(server.channel().id())
        .saying("lunch at noon");
    app.cache(&other);
    delete_logged(app, &other);

    app.action_labeled(REMOVE_HISTORY).press(&message);
    app.elapse(SAVE_WAIT);
    app.restart();

    assert!(!shows_deleted(app, 900), "{:?}", drawn(app, 900));
    assert!(shows_deleted(app, 901), "{:?}", drawn(app, 901));
});

scenario!(clear_log_in_settings_still_asks_first, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &in_known_channel(app, 900));
    app.pick(1);

    app.setting("clearSaved").press();

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(turning_the_logger_off_lets_kept_deletes_through, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    app.gateway(Event::MessageCreate, &message);
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    app.setting("MessageLogger").switch(false);

    assert!(app.edited().is_some(), "the kept delete never reached Discord");
});

scenario!(turning_the_module_off_lets_kept_deletes_through, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).in_channel(77).saying("elsewhere");
    app.gateway(Event::MessageCreate, &message);
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    app.restart();

    assert!(app.edited().is_some(), "the kept delete never reached Discord");
});

scenario!(logging_makes_no_requests, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("first").file("beach.png");
    app.gateway(Event::MessageCreate, &message);
    app.gateway(Event::MessageUpdate, &Message::new(900).saying("second"));
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    assert!(shows_deleted(app, 900));
    assert_eq!(app.requests(), []);
});

fn in_known_channel(app: &App, id: u64) -> Message {
    let server = app.server();
    let message = Message::new(id)
        .in_server(server)
        .in_channel(server.channel().id())
        .saying("see you tomorrow");
    app.cache(&message);
    message
}

fn delete_logged(app: &App, message: &Message) {
    app.gateway(Event::MessageCreate, message);
    assert!(app.receive(Event::MessageDelete, message).is_none());
}

fn export(app: &App) -> String {
    phoenix_runtime::press("message-logger", "exportLog");
    app.elapse(Duration::ZERO);
    app.copied().pop().expect("the log is on the clipboard")
}

scenario!(history_survives_a_restart, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &in_known_channel(app, 900));

    app.elapse(SAVE_WAIT);
    app.restart();

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(nothing_is_written_before_the_save_is_due, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &in_known_channel(app, 900));
    assert!(shows_deleted(app, 900));

    app.restart();

    assert_eq!(drawn(app, 900), []);
});

scenario!(unattributed_entries_are_never_saved, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &Message::new(900).in_channel(77).saying("elsewhere"));
    assert!(shows_deleted(app, 900));

    app.elapse(SAVE_WAIT);
    app.restart();

    assert_eq!(drawn(app, 900), []);
});

scenario!(hidden_channel_messages_are_never_saved, |app| {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let message = Message::new(900)
        .in_server(server)
        .in_channel(server.channel().id())
        .saying("not in the account's cache");
    delete_logged(app, &message);
    assert!(shows_deleted(app, 900));

    app.elapse(SAVE_WAIT);
    app.restart();

    assert_eq!(drawn(app, 900), []);
});

scenario!(ignored_user_is_not_logged, |app| {
    app.setting("MessageLogger").switch(true);
    let user = app.user();
    app.setting("ignoreUsers").text(&user.id().to_string());
    let message = Message::new(900).by(user.id()).saying("hidden");
    app.gateway(Event::MessageCreate, &message);

    assert!(app.receive(Event::MessageDelete, &message).is_some());

    assert_eq!(drawn(app, 900), []);
});

scenario!(bots_are_ignored_by_default, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).from_bot().saying("beep");
    app.gateway(Event::MessageCreate, &message);

    assert!(app.receive(Event::MessageDelete, &message).is_some());

    assert_eq!(drawn(app, 900), []);
});

scenario!(muted_channel_is_ignored_when_asked, |app| {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let channel = server.channel().muted().id();
    let first = Message::new(901).in_server(server).in_channel(channel);
    delete_logged(app, &first.saying("muted but logged"));
    assert!(shows_deleted(app, 901));

    app.setting("ignoreMuted").switch(true);
    let second = Message::new(902).in_server(server).in_channel(channel);
    app.gateway(Event::MessageCreate, &second);

    assert!(app.receive(Event::MessageDelete, &second).is_some());
    assert_eq!(drawn(app, 902), []);
    assert_eq!(drawn(app, 901), []);
});

scenario!(menu_row_adds_the_user_to_the_ignore_list, |app| {
    app.setting("MessageLogger").switch(true);
    let user = app.user();
    let row = app.user_action();
    assert_eq!(row.label(), "Ignore in Message Logger");
    assert!(row.shown_on(user));

    row.press(user);

    assert!(!row.shown_on(user));
    let message = Message::new(900).by(user.id()).saying("hidden");
    app.gateway(Event::MessageCreate, &message);
    assert!(app.receive(Event::MessageDelete, &message).is_some());
    assert_eq!(drawn(app, 900), []);
});

scenario!(export_copies_the_front_accounts_log, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &in_known_channel(app, 900));
    delete_logged(
        app,
        &Message::new(901).in_channel(77).saying("unattributed"),
    );

    let copied = export(app);

    assert!(
        copied.starts_with(&format!(r#"{{"version":1,"account":"{}","#, app.me())),
        "{copied}"
    );
    assert!(copied.ends_with("]}"), "{copied}");
    assert!(copied.contains("see you tomorrow"), "{copied}");
    assert!(!copied.contains("unattributed"), "{copied}");
    assert_eq!(
        app.toasts().last().map(String::as_str),
        Some("Copied 1 logged message")
    );
});

scenario!(turning_persistence_off_erases_the_saved_history, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &in_known_channel(app, 900));
    app.elapse(SAVE_WAIT);

    app.setting("keepAcrossRestarts").switch(false);
    app.restart();

    assert_eq!(drawn(app, 900), []);
});

scenario!(storage_makes_no_requests, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &in_known_channel(app, 900));
    app.elapse(SAVE_WAIT);
    app.restart();
    assert!(shows_deleted(app, 900));

    export(app);

    assert_eq!(app.requests(), []);
});

fn header_button() -> bool {
    phoenix_runtime::wasm_slots("message-logger").contains(&MountSlot::HeaderActions)
}

fn both_on(app: &App) {
    app.setting("MessageLogger").switch(true);
    app.setting("MessageLoggerEnhanced").switch(true);
}

fn open_log(app: &App) {
    app.button(MountSlot::HeaderActions).press();
}

fn texts(app: &App) -> Vec<String> {
    app.page().texts().into_iter().map(str::to_owned).collect()
}

fn lists(app: &App, text: &str) -> bool {
    texts(app).iter().any(|shown| shown.contains(text))
}

fn press(app: &App, label: &str) {
    let page = app.page();
    let at = page
        .buttons()
        .iter()
        .position(|shown| *shown == label)
        .unwrap_or_else(|| panic!("no {label:?} button in {:?}", page.buttons()));
    page.press(at);
}

fn ghost_ping(app: &App, id: u64) -> Message {
    let server = app.server();
    let message = Message::new(id)
        .in_server(server)
        .in_channel(server.channel().id())
        .saying(&format!("<@{}> where are you", app.me()));
    app.cache(&message);
    message
}

scenario!(enhanced_needs_the_base_toggle, |app| {
    app.setting("MessageLoggerEnhanced").switch(true);

    assert!(!header_button());

    app.setting("MessageLogger").switch(true);

    assert!(header_button());
});

scenario!(header_button_opens_the_window, |app| {
    both_on(app);
    let button = app.button(MountSlot::HeaderActions);
    assert_eq!(button.label(), "Message log");

    button.press();

    assert_eq!(app.page().title(), "Message log");
    assert!(
        lists(app, "No deleted or edited messages yet."),
        "{:?}",
        texts(app)
    );
});

scenario!(window_lists_deleted_and_edited, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    let server = app.server();
    let channel = server.channel().id();
    let edited = Message::new(901)
        .in_server(server)
        .in_channel(channel)
        .saying("first");
    app.cache(&edited);
    app.gateway(Event::MessageCreate, &edited);
    app.gateway(
        Event::MessageUpdate,
        &Message::new(901)
            .in_server(server)
            .in_channel(channel)
            .saying("second"),
    );

    open_log(app);

    let shown = texts(app);
    assert!(lists(app, "see you tomorrow"), "{shown:?}");
    assert!(shown.iter().any(|text| text == "second"), "{shown:?}");
    assert!(
        shown.iter().any(|text| text.starts_with("first (edited ")),
        "{shown:?}"
    );
    assert!(lists(app, "2 messages, "), "{shown:?}");
    let page = app.page();
    let avatars = page.images();
    assert_eq!(avatars.len(), 2, "{avatars:?}");
    assert!(
        avatars
            .iter()
            .all(|url| url.starts_with("https://cdn.discordapp.com/")),
        "{avatars:?}"
    );
    assert_eq!(page.buttons().iter().filter(|label| **label == "Remove").count(), 2);
});

scenario!(search_narrows_the_list, |app| {
    both_on(app);
    let kept = in_known_channel(app, 900);
    delete_logged(app, &kept);
    let server = app.server();
    let other = Message::new(901)
        .in_server(server)
        .in_channel(server.channel().id())
        .saying("lunch at noon");
    app.cache(&other);
    delete_logged(app, &other);
    app.action_labeled("Open Message Log").press(&kept);
    assert!(lists(app, "lunch at noon"), "{:?}", texts(app));

    app.page().type_text(0, "TOMORROW");

    assert!(lists(app, "see you tomorrow"), "{:?}", texts(app));
    assert!(!lists(app, "lunch at noon"), "{:?}", texts(app));
});

scenario!(ghost_ping_tab_lists_the_deleted_mention, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    delete_logged(app, &ghost_ping(app, 902));
    open_log(app);

    app.page().pick("ghost");

    assert!(lists(app, "where are you"), "{:?}", texts(app));
    assert!(!lists(app, "see you tomorrow"), "{:?}", texts(app));
});

scenario!(remove_takes_the_row_out_and_clears_the_red, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    open_log(app);
    assert!(lists(app, "see you tomorrow"), "{:?}", texts(app));

    press(app, "Remove");

    assert!(!lists(app, "see you tomorrow"), "{:?}", texts(app));
    assert!(!shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(window_lists_only_the_front_accounts_rows, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    delete_logged(
        app,
        &Message::new(901).in_channel(77).saying("unattributed"),
    );
    assert!(shows_deleted(app, 901));

    open_log(app);

    assert!(lists(app, "see you tomorrow"), "{:?}", texts(app));
    assert!(!lists(app, "unattributed"), "{:?}", texts(app));
});

scenario!(ghost_ping_banner_is_off_by_default, |app| {
    both_on(app);

    delete_logged(app, &ghost_ping(app, 902));

    assert_eq!(app.banners(), []);
});

scenario!(ghost_ping_banner_names_who_pinged, |app| {
    both_on(app);
    app.setting("notifyGhostPings").switch(true);

    delete_logged(app, &ghost_ping(app, 902));

    let banners = app.banners();
    assert_eq!(banners.len(), 1, "{banners:?}");
    assert!(
        banners[0].title.starts_with("someone pinged you in "),
        "{banners:?}"
    );
    assert!(banners[0].title.ends_with(" and deleted it"), "{banners:?}");
});

scenario!(the_window_makes_no_requests, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    delete_logged(app, &ghost_ping(app, 902));
    open_log(app);
    app.page().type_text(0, "where");
    app.page().pick("deleted");

    press(app, "Remove");

    assert!(!lists(app, "where are you"), "{:?}", texts(app));
    assert_eq!(app.requests(), []);
});
