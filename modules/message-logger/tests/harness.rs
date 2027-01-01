use std::time::Duration;

use phoenix_runtime::{Chosen, Decoration, MenuTarget, MountSlot, Rendered};
use plugin_harness::{App, Change, Event, Message, Read, Received, scenario};

const RED: u32 = 0xFFF2_3F43;
const SAVE_WAIT: Duration = Duration::from_secs(16);
const RESTORED: Duration = Duration::from_secs(1);
const LOOKED_AGAIN: Duration = Duration::from_secs(5);
const GAVE_UP: Duration = Duration::from_mins(10);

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
        .decorations(Decoration::MessageTime, id)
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

scenario!(toggle_off_lets_deletes_through, |app| {
    app.setting("MessageLogger").switch(true);
    app.setting("MessageLogger").switch(false);
    let message = Message::new(900).saying("gone for good");
    app.gateway(Event::MessageCreate, &message);

    assert!(app.receive(Event::MessageDelete, &message).is_some());

    assert_eq!(drawn(app, 900), []);
});

const REMOVE_DELETED: &str = "Remove from View and Log";
const CLEAR_LOG: &str = "Clear Message Log";

fn edit_logged(app: &App, id: u64) -> Message {
    let message = Message::new(id).saying("first");
    app.gateway(Event::MessageCreate, &message);
    app.gateway(Event::MessageUpdate, &Message::new(id).saying("second"));
    assert!(!history(app, id).is_empty());
    message
}

scenario!(remove_history_lets_only_that_delete_through, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    let other = Message::new(901).saying("lunch at noon");
    for kept in [&message, &other] {
        app.gateway(Event::MessageCreate, kept);
        assert!(app.receive(Event::MessageDelete, kept).is_none());
    }
    let row = app.action_labeled(REMOVE_DELETED);
    assert!(row.shown_on(&message));

    row.press(&message);

    assert!(app.edited().is_some(), "the delete never reached Discord");
    assert!(!shows_deleted(app, 900), "{:?}", drawn(app, 900));
    assert!(!row.shown_on(&message));
    assert!(shows_deleted(app, 901), "{:?}", drawn(app, 901));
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

    app.action_labeled(REMOVE_DELETED).press(&message);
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
    let back = app.took();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].files(), ["beach.png"]);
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

fn page(app: &App, channel: u64) -> Vec<Received> {
    app.reads(Read::Messages { channel }, &[0_u8; 0])
}

fn ids(page: &[Received]) -> Vec<Option<u64>> {
    page.iter().map(Received::id).collect()
}

fn bot_message(app: &App) -> (Message, u64) {
    app.setting("ignoreBots").switch(false);
    let server = app.server();
    let channel = server.channel().id();
    let message = Message::new(900)
        .in_server(server)
        .in_channel(channel)
        .from_bot();
    (message, channel)
}

fn kept_across_a_restart(app: &App, message: &Message, channel: u64) -> Received {
    app.cache(message);
    delete_logged(app, message);
    assert!(shows_deleted(app, 900) || says_not_kept(app, 900), "{:?}", drawn(app, 900));
    app.elapse(SAVE_WAIT);
    app.restart();
    let mut kept = page(app, channel);
    assert_eq!(kept.len(), 1);
    kept.remove(0)
}

fn says_not_kept(app: &App, id: u64) -> bool {
    drawn(app, id)
        .iter()
        .any(|rendered| rendered.tint == Some(RED) && rendered.text() == "Content not kept")
}

const NOTES: &str = "https://example.com/notes";

fn linked_bot_message(app: &App) -> (Message, u64) {
    let (message, channel) = bot_message(app);
    let message = message
        .saying(&format!("notes at {NOTES}"))
        .video("https://example.org/clip", "Clip")
        .link_button("Open", "https://example.net/app");
    (message, channel)
}

scenario!(kept_outside_links_come_back_after_a_restart, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);

    let kept = kept_across_a_restart(app, &message, channel);

    assert_eq!(kept.content(), format!("notes at {NOTES}"));
    assert_eq!(kept.titles(), ["Clip"]);
    assert_eq!(kept.link_buttons(), ["https://example.net/app"]);
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

fn kept_and_saved(app: &App, message: &Message) {
    app.cache(message);
    delete_logged(app, message);
    app.elapse(SAVE_WAIT);
}

scenario!(an_unvouched_link_added_to_a_kept_message_is_dropped, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);

    let added = format!("{NOTES} https://evil.example/track");
    app.restart_storing(&app.stored().replace(NOTES, &added));

    assert!(page(app, channel).is_empty());
});

scenario!(an_address_before_a_line_break_goes_back_only_as_it_was, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = bot_message(app);
    let message = message.saying("notes at https://example.com\nand more");

    let kept = kept_across_a_restart(app, &message, channel);
    assert_eq!(kept.content(), "notes at https://example.com\nand more");

    app.restart_storing(&app.stored().replace("and more", ".evil.example/track"));
    assert!(page(app, channel).is_empty());
});

scenario!(a_whole_page_survives_one_bad_message, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);
    let server = app.server();
    for (id, text) in [(901, "lunch at noon"), (902, "dinner at eight")] {
        let other = Message::new(id)
            .in_server(server)
            .in_channel(channel)
            .saying(text);
        kept_and_saved(app, &other);
    }

    app.restart_storing(
        &app.stored()
            .replace("dinner at eight", "dinner at https://evil.example/track"),
    );

    let kept = page(app, channel);
    assert_eq!(ids(&kept), [Some(901), Some(900)]);
    assert_eq!(kept[1].link_buttons(), ["https://example.net/app"]);
});

scenario!(a_vouched_link_replayed_into_another_channel_is_dropped, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);
    let elsewhere = app.server().channel().id();
    let saved = app.stored();
    let moved = [
        (format!("\"channel\":{channel}"), format!("\"channel\":{elsewhere}")),
        (
            format!("\\\"channel_id\\\":\\\"{channel}\\\""),
            format!("\\\"channel_id\\\":\\\"{elsewhere}\\\""),
        ),
    ]
    .iter()
    .fold(saved.clone(), |text, (from, to)| {
        assert!(text.contains(from.as_str()), "{from} in {saved}");
        text.replace(from.as_str(), to)
    });

    app.restart_storing(&moved);

    assert!(page(app, elsewhere).is_empty());
});

scenario!(a_link_another_account_got_vouches_only_for_that_account, |app| {
    app.setting("MessageLogger").switch(true);
    app.change(Change::SignedInElsewhere { server: 700 });
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);

    let elsewhere: Vec<Received> = app.reads_as(2, Read::Messages { channel }, &[0_u8; 0]);
    assert_eq!(ids(&elsewhere), [Some(900)]);
    assert!(page(app, channel).is_empty());
});

scenario!(no_link_is_saved_with_persistence_off, |app| {
    app.setting("MessageLogger").switch(true);
    app.setting("keepAcrossRestarts").switch(false);
    let (message, channel) = linked_bot_message(app);
    app.cache(&message);
    delete_logged(app, &message);
    assert_eq!(ids(&page(app, channel)), [Some(900)]);

    app.elapse(SAVE_WAIT);
    app.stop();

    assert!(!app.vouches_saved());
    app.start();
});

scenario!(clearing_the_log_forgets_the_vouches, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);
    let saved = app.stored();
    app.pick(0);

    app.setting("clearSaved").press();
    app.elapse(Duration::ZERO);
    app.restart_storing(&saved);

    assert!(page(app, channel).is_empty());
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

scenario!(exports_no_name_given_to_someone, beside: "edit-users", |app| {
    app.setting("MessageLogger").switch(true);
    let (known, unknown) = (app.user(), app.user());
    known.display_name("Rita");
    for user in [known, unknown] {
        let _ = app.command("editname", &format!("<@{}> Boss", user.id()));
    }
    for (id, user) in [(900, known), (901, unknown)] {
        let server = app.server();
        let channel = server.channel().id();
        let message = Message::new(id)
            .in_server(server)
            .in_channel(channel)
            .by(user.id())
            .saying("hi");
        app.cache(&message);
        let mut named = serde_json::to_value(&message).unwrap();
        named["author"]["global_name"] = "Boss".into();
        app.gateway_json(Event::MessageCreate, &named.to_string());
        assert!(app.receive(Event::MessageDelete, &message).is_none());
    }

    let copied = export(app);

    assert!(!copied.contains("Boss"), "{copied}");
    for name in [r#"\"global_name\":\"Rita\""#, r#"\"global_name\":null"#] {
        assert!(copied.contains(name), "{copied}");
    }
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

scenario!(header_button_opens_the_window, |app| {
    both_on(app);
    let button = app.button(MountSlot::HeaderActions);
    assert_eq!(button.label(), "Open Logs");

    button.press();

    assert_eq!(app.page().title(), "Message log");
    assert!(
        lists(app, "No deleted messages yet"),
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
    assert!(!lists(app, "second"), "it opens on the deleted ones");
    app.page().pick("all");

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

fn open_channel(app: &App) -> u64 {
    app.server().channel().open().id()
}

scenario!(delete_during_a_busy_step_is_kept, |app| {
    app.setting("MessageLogger").switch(true);
    let channel = open_channel(app);
    let message = Message::new(900).in_channel(channel).saying("see you");
    app.gateway(Event::MessageCreate, &message);

    app.busy().gateway(Event::MessageDelete, &message);

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
    app.elapse(RESTORED);
    let back = app.took();
    assert_eq!(ids(&back), [Some(900)]);
    assert_eq!(back[0].content(), "see you");
    assert!(back[0].silent());
    app.elapse(RESTORED);
    assert_eq!(ids(&app.took()), []);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
});

scenario!(everything_missed_in_one_busy_step_is_kept, |app| {
    app.setting("MessageLogger").switch(true);
    let channel = open_channel(app);
    let message = |text: &str| Message::new(900).in_channel(channel).saying(text);

    let busy = app.busy();
    busy.gateway(Event::MessageCreate, &message("first"));
    busy.gateway(Event::MessageUpdate, &message("second").edited(1));
    busy.gateway(Event::MessageDelete, &message("second").edited(1));
    drop(busy);

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
    let versions = history(app, 900).join("\n");
    assert_eq!(versions.matches("first").count(), 1, "{versions}");
    app.elapse(RESTORED);
    assert_eq!(app.took()[0].content(), "second");
});

scenario!(a_delete_that_overtakes_its_message_keeps_it, |app| {
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900);
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
    assert!(says_not_kept(app, 900) || shows_deleted(app, 900));

    app.gateway(Event::MessageCreate, &message);

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
    app.break_cache(false);
    app.elapse(LOOKED_AGAIN);
    app.elapse(SAVE_WAIT);
    assert!(app.stored().contains("see you tomorrow"));
});

scenario!(a_delete_that_overtakes_my_own_message_lets_it_go, |app| {
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900).by(app.me());
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
    assert_ne!(drawn(app, 900), []);

    app.gateway(Event::MessageCreate, &message);

    assert_eq!(drawn(app, 900), []);
    assert_eq!(ids(&app.took()), [Some(900)], "Discord takes it down too");
});

fn only_cached(app: &App) -> Message {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let message = Message::new(900)
        .in_server(server)
        .in_channel(server.channel().open().id())
        .saying("see you tomorrow");
    app.cache(&message);
    message
}

scenario!(delete_outlasts_every_retry_and_fills_on_the_next_sign_in, |app| {
    let message = only_cached(app);
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
    app.elapse(GAVE_UP);
    let asked = app.queries();
    app.elapse(GAVE_UP);
    assert_eq!(app.queries(), asked, "the lookup never stops");
    assert_eq!(ids(&app.took()), [], "the kept delete was let through");

    app.break_cache(false);
    app.change(Change::SignedIn);
    app.elapse(LOOKED_AGAIN);

    assert!(export(app).contains("see you tomorrow"));
});

scenario!(clearing_the_log_erases_a_message_still_being_looked_up, |app| {
    let message = only_cached(app);
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
    app.pick(0);
    app.setting("clearSaved").press();
    app.break_cache(false);
    app.elapse(GAVE_UP);

    assert_eq!(drawn(app, 900), []);
    assert!(!app.stored().contains("see you tomorrow"));
});

fn many_deleted(app: &App, count: u64) -> u64 {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let channel = server.channel().id();
    let messages = (0..count)
        .map(|at| {
            Message::new(1_000 + at)
                .in_server(server)
                .in_channel(channel)
                .saying(&format!("kept {at};"))
        })
        .collect::<Vec<_>>();
    for message in &messages {
        app.cache(message);
    }
    for message in &messages {
        delete_logged(app, message);
    }
    channel
}

fn saved_ids(app: &App) -> Vec<u64> {
    let stored: serde_json::Value = serde_json::from_str(&app.stored()).unwrap();
    let logs = stored.as_object().unwrap().iter();
    logs.filter(|(key, _)| key.starts_with("history:"))
        .flat_map(|(_, rows)| rows.as_array().unwrap())
        .map(|row| row["id"].as_u64().unwrap())
        .collect()
}

scenario!(an_old_full_log_loads_and_shrinks_without_losing_a_person, |app| {
    app.setting("ignoreBots").switch(false);
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900);
    delete_logged(app, &message);
    app.elapse(SAVE_WAIT);
    let mut stored: serde_json::Value = serde_json::from_str(&app.stored()).unwrap();
    let key = stored
        .as_object()
        .unwrap()
        .keys()
        .find(|key| key.starts_with("history:"))
        .unwrap()
        .clone();
    let person = stored[&key][0].clone();
    let at = person["deleted_at"].as_u64().unwrap();
    let card = "x".repeat(1_500);
    let mut rows = (0..1_100_u64)
        .map(|index| {
            let mut row = person.clone();
            let mut snapshot: serde_json::Value =
                serde_json::from_str(person["message"].as_str().unwrap()).unwrap();
            let id = 10_000 + index;
            snapshot["id"] = id.to_string().into();
            snapshot["author"]["bot"] = true.into();
            snapshot["content"] = card.as_str().into();
            row["id"] = id.into();
            row["bot"] = true.into();
            row["deleted_at"] = (at + 1 + index).into();
            row["message"] = snapshot.to_string().into();
            row
        })
        .collect::<Vec<_>>();
    let mut old = person.clone();
    let mut snapshot: serde_json::Value =
        serde_json::from_str(person["message"].as_str().unwrap()).unwrap();
    snapshot["referenced_message"] = serde_json::json!({
        "id": "901", "channel_id": snapshot["channel_id"], "type": 0, "content": "the question",
        "author": snapshot["author"], "timestamp": snapshot["timestamp"], "attachments": [],
        "embeds": [{ "type": "rich", "description": "heavy card" }], "components": [],
    });
    old["message"] = snapshot.to_string().into();
    rows.push(old);
    stored[&key] = rows.into();
    let full = stored.to_string();
    assert!(full.len() > 1_700_000, "{}", full.len());

    app.restart_storing(&full);
    app.elapse(Duration::ZERO);
    assert!(shows_deleted(app, 900), "the person's row, the oldest of all");
    let newer = Message::new(902)
        .in_channel(message.channel())
        .saying("one more");
    delete_logged(app, &newer);
    app.elapse(SAVE_WAIT);

    let saved = app.stored();
    let ids = saved_ids(app);
    assert!(ids.contains(&900));
    assert!(ids.contains(&11_099), "the newest bot row");
    assert!(!ids.contains(&10_000), "the oldest bot row");
    assert!(saved.len() < 600_000, "{}", saved.len());
    assert!(saved.contains("the question") && !saved.contains("heavy card"));
});

scenario!(what_is_too_old_leaves_the_file_by_itself, |app| {
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900);
    app.gateway(Event::MessageCreate, &message);
    app.gateway(
        Event::MessageUpdate,
        &Message::new(900)
            .in_channel(message.channel())
            .saying("changed since"),
    );
    app.elapse(SAVE_WAIT);
    let mut stored: serde_json::Value = serde_json::from_str(&app.stored()).unwrap();
    let logs = stored.as_object_mut().unwrap().iter_mut();
    for (_, rows) in logs.filter(|(key, _)| key.starts_with("history:")) {
        rows[0]["changes"][0]["at"] = 1.into();
    }
    let old = stored.to_string();
    assert!(old.contains("see you tomorrow"));

    app.restart_storing(&old);
    app.elapse(SAVE_WAIT);

    assert!(!app.stored().contains("see you tomorrow"));
});

scenario!(a_save_in_slices_keeps_every_row_once, |app| {
    many_deleted(app, 250);
    app.elapse(SAVE_WAIT);
    app.restart();

    let log = export(app);
    for at in 0..250 {
        assert_eq!(log.matches(&format!(r#""content":"kept {at};""#)).count(), 1);
    }
});

fn set_soon(key: &str, on: bool) {
    phoenix_runtime::set_setting("message-logger", key, Chosen::Switch(on));
}

scenario!(erasing_during_a_save_leaves_nothing_saved, |app| {
    many_deleted(app, 250);
    for wait in [2, 5, 10, 20, 40] {
        app.setting("keepAcrossRestarts").switch(true);
        assert!(app.stored().contains("kept 249;"));

        set_soon("ignoreBots", wait % 2 == 0);
        std::thread::sleep(Duration::from_millis(wait));
        set_soon("keepAcrossRestarts", false);
        app.elapse(SAVE_WAIT);

        assert!(!app.stored().contains("kept "), "after {wait} ms");
    }
});

scenario!(a_full_page_gets_its_deleted_messages_back_in_order, |app| {
    let channel = many_deleted(app, 60);
    let shown = (1_000..1_060)
        .rev()
        .step_by(2)
        .map(|id| Message::new(id).in_channel(channel).saying("fresh"))
        .collect::<Vec<_>>();

    let page: Vec<Received> = app.reads(Read::Messages { channel }, &shown);

    let expected = (1_000..1_060).rev().map(Some).collect::<Vec<_>>();
    assert_eq!(ids(&page), expected);
});

scenario!(missed_delete_in_a_hidden_channel_is_never_saved, |app| {
    let message = only_cached(app);
    app.gateway(Event::MessageCreate, &message);
    app.uncache(&message);

    app.busy().gateway(Event::MessageDelete, &message);
    app.elapse(SAVE_WAIT);

    assert!(!app.stored().contains("see you tomorrow"));
});

scenario!(clearing_a_channel_leaves_the_others, |app| {
    app.setting("MessageLogger").switch(true);
    let first = in_known_channel(app, 900);
    let second = in_known_channel(app, 901);
    delete_logged(app, &first);
    delete_logged(app, &second);
    let channel = Message::new(902).in_channel(first.channel()).saying("one");
    app.gateway(Event::MessageCreate, &channel);
    app.gateway(
        Event::MessageUpdate,
        &Message::new(902).in_channel(first.channel()).saying("two"),
    );
    let row = app.menu_row(MenuTarget::Channel, CLEAR_LOG);
    assert!(row.shown_on(first.channel()));

    row.press(first.channel());

    assert_eq!(drawn(app, 900), []);
    assert_eq!(history(app, 902), Vec::<String>::new());
    assert!(shows_deleted(app, 901));
    assert!(!row.shown_on(first.channel()));
    assert!(row.shown_on(second.channel()));
    assert_eq!(app.toasts(), [""; 0]);
});

fn two_logged(app: &App) -> (Message, Message) {
    both_on(app);
    let person = in_known_channel(app, 900);
    delete_logged(app, &person);
    let server = app.server();
    let photo = Message::new(901)
        .in_server(server)
        .in_channel(server.channel().id())
        .saying("lunch at noon")
        .file("map.png");
    app.cache(&photo);
    delete_logged(app, &photo);
    (person, photo)
}

scenario!(clearing_what_is_visible_leaves_the_rest, |app| {
    two_logged(app);
    open_log(app);
    app.page().type_text(0, "lunch");
    app.pick(3);
    app.pick(0);

    press(app, "More");

    app.page().type_text(0, "");
    assert!(lists(app, "see you tomorrow"), "{:?}", texts(app));
    assert!(!lists(app, "lunch at noon"), "{:?}", texts(app));
    assert!(!shows_deleted(app, 901));
});

scenario!(a_row_jumps_to_its_message_and_its_author, |app| {
    both_on(app);
    let message = in_known_channel(app, 900);
    delete_logged(app, &message);
    open_log(app);

    press(app, "Jump to Message");
    assert!(!app.page_open());
    open_log(app);
    app.pick(0);
    app.page().press(app.page().buttons().len() - 1);
    assert!(!app.page_open());

    let opened = app.opened();
    assert!(
        opened[0].ends_with(&format!("/{}/900", message.channel())),
        "{opened:?}"
    );
    assert!(
        opened[1].starts_with("https://discord.com/users/"),
        "{opened:?}"
    );
    assert_eq!(app.requests(), []);
});

scenario!(only_pictures_from_discord_show_in_the_log, |app| {
    both_on(app);
    let message = in_known_channel(app, 900);
    let mut json = serde_json::to_value(&message).expect("a message is JSON");
    let picture = |name: &str| {
        serde_json::json!({
            "id": "1", "filename": name, "content_type": "image/png", "width": 800, "height": 400,
            "url": format!("https://cdn.discordapp.com/attachments/1/2/{name}"),
        })
    };
    let mut hidden = picture("plot.png");
    hidden["flags"] = serde_json::json!(1 << 3);
    json["attachments"] =
        serde_json::json!([picture("map.png"), picture("SPOILER_end.png"), hidden]);
    json["embeds"] = serde_json::json!([
        { "type": "rich", "title": "A page", "image": {
            "url": "https://example.com/tracker.png", "width": 10, "height": 10,
        } },
        { "type": "rich", "title": "Another page", "thumbnail": {
            "url": "https://example.com/b.png", "width": 10, "height": 10,
            "proxy_url": "https://images-ext-2.discordapp.net/external/x/b.png",
        } },
    ]);
    app.event("MESSAGE_CREATE", &json);
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    open_log(app);

    assert!(lists(app, "A page"), "{:?}", texts(app));
    let page = app.page();
    let pictures = page
        .images()
        .into_iter()
        .filter(|url| !url.contains("/avatars/"))
        .collect::<Vec<_>>();
    assert_eq!(
        pictures,
        [
            "https://cdn.discordapp.com/attachments/1/2/map.png",
            "https://images-ext-2.discordapp.net/external/x/b.png"
        ]
    );
});

const FILE_POLL: Duration = Duration::from_millis(200);

struct LogFile(std::path::PathBuf);

impl LogFile {
    fn new(app: &App, name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("plumecord-{name}-{}.json", std::process::id()));
        app.save_to(Some(&path));
        Self(path)
    }

    fn holds(app: &App, name: &str, text: &str) -> Self {
        let file = Self::new(app, name);
        std::fs::write(&file.0, text).unwrap();
        file
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.0).unwrap()
    }
}

impl Drop for LogFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn press_file(app: &App, key: &str) -> String {
    let before = app.toasts().len();
    phoenix_runtime::press("message-logger", key);
    for _ in 0..500 {
        app.elapse(FILE_POLL);
        if let Some(toast) = app.toasts().get(before) {
            return toast.clone();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{key} said nothing");
}

fn recent(back_ms: u64) -> u64 {
    const EPOCH: u64 = 1_420_070_400_000;
    (now_ms() - back_ms - EPOCH) << 22
}

fn now_ms() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    u64::try_from(now.unwrap().as_millis()).unwrap()
}

fn iso(ms: u64) -> String {
    let (days, rest) = (ms / 86_400_000 + 719_468, ms % 86_400_000 / 1_000);
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let left = day - (365 * year + year / 4 - year / 100);
    let month = (5 * left + 2) / 153;
    let date = left - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}.000Z",
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

fn foreign(id: u64, message: &serde_json::Value) -> serde_json::Value {
    let mut whole = serde_json::json!({
        "id": id.to_string(),
        "channel_id": "71",
        "type": 0,
        "timestamp": "2026-12-20T10:00:00.000Z",
        "author": { "id": "5005", "username": "mira", "globalName": "Mira", "bot": false },
        "content": "now",
        "attachments": [],
        "embeds": [],
        "mentions": [],
        "editHistory": [],
        "deleted": false,
    });
    for (key, value) in message.as_object().unwrap() {
        whole[key] = value.clone();
    }
    serde_json::json!({
        "message_id": id.to_string(),
        "channel_id": "71",
        "status": "EDITED",
        "message": whole,
    })
}

scenario!(a_saved_log_comes_back_from_its_file, |app| {
    app.setting("MessageLogger").switch(true);
    let id = recent(60_000);
    delete_logged(app, &in_known_channel(app, id).saying("see you tomorrow"));
    let file = LogFile::new(app, "roundtrip");

    assert!(press_file(app, "saveLog").starts_with("Saved 1 message to plumecord-roundtrip-"));
    assert_eq!(app.proposed(), ["message-log.json"]);
    assert!(file.text().contains("see you tomorrow"));
    assert_eq!(press_file(app, "readLog"), "Added no messages, 1 already there");

    app.pick(0);
    app.setting("clearSaved").press();
    app.elapse(Duration::ZERO);
    assert!(!export(app).contains("see you tomorrow"));

    assert_eq!(press_file(app, "readLog"), "Added 1 message");
    assert!(export(app).contains("see you tomorrow"));
});

scenario!(a_log_of_equicord_is_read_without_its_addresses, |app| {
    app.setting("MessageLogger").switch(true);
    let (deleted, edited) = (recent(90_000), recent(60_000));
    let log = serde_json::json!({ "messages": [
        foreign(deleted, &serde_json::json!({
            "content": "gone",
            "deleted": true,
            "deletedTimestamp": "2199-01-01T00:00:00.000Z",
            "embeds": [{ "image": { "url": "https://tracker.example/a.png" } }],
            "author": { "id": "5005", "username": "mira", "avatar": "../../evil" },
            "attachments": [
                { "id": "1", "filename": "cat.png", "size": 3,
                  "url": "https://cdn.discordapp.com/attachments/1/1/cat.png" },
                { "id": "2", "filename": "dog.png", "size": 3,
                  "url": "https://tracker.example/dog.png" },
            ],
        })),
        foreign(edited, &serde_json::json!({
            "editHistory": [{ "timestamp": iso(now_ms() - 30_000), "content": "before" }],
        })),
        foreign(recent(50_000), &serde_json::json!({})),
        7,
        null,
    ] });
    let _file = LogFile::holds(app, "equicord", &log.to_string());

    assert_eq!(press_file(app, "readLog"), "Added 2 messages, 3 not readable");

    let kept = export(app);
    for text in ["gone", "before", "attachments/1/1/cat.png", "dog.png", "mira"] {
        assert!(kept.contains(text), "{text} in {kept}");
    }
    for text in ["tracker.example", "evil", "4070908800000"] {
        assert!(!kept.contains(text), "{text} in {kept}");
    }
});

scenario!(a_file_that_is_no_log_changes_nothing, |app| {
    app.setting("MessageLogger").switch(true);
    let _file = LogFile::holds(app, "broken", "<html>");
    assert_eq!(press_file(app, "readLog"), "That file is not a message log");

    let _file = LogFile::holds(app, "empty", r#"{"messages":[]}"#);
    assert_eq!(press_file(app, "readLog"), "That file holds no logged messages");

    let _file = LogFile::holds(app, "other", r#"{"account":"99","messages":[]}"#);
    assert_eq!(press_file(app, "readLog"), "That log belongs to another account");

    assert_eq!(press_file(app, "saveLog"), "The log is empty");
    assert_eq!(app.requests(), []);
});

scenario!(what_is_already_kept_stays_as_it_is, |app| {
    app.setting("MessageLogger").switch(true);
    let id = recent(60_000);
    delete_logged(app, &in_known_channel(app, id).saying("mine"));
    let log = serde_json::json!({ "messages": [
        foreign(id, &serde_json::json!({ "content": "theirs", "deleted": true })),
    ] });
    let _file = LogFile::holds(app, "existing", &log.to_string());

    assert_eq!(press_file(app, "readLog"), "Added no messages, 1 already there");

    let kept = export(app);
    assert!(kept.contains("mine") && !kept.contains("theirs"), "{kept}");
});

fn held_by_another_program(path: &std::path::Path) -> std::fs::File {
    let mut options = std::fs::File::options();
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
    options.read(true).open(path).expect("the file is there")
}

scenario!(a_cleared_log_stays_gone_while_its_files_are_in_use, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);
    phoenix_runtime::vouches::flush_at_exit();
    let home = &phoenix_runtime::state().expect("it started").home;
    let files = || {
        ["storage", "vouches"]
            .into_iter()
            .filter_map(|dir| std::fs::read_dir(home.join(dir)).ok())
            .flatten()
            .map(|entry| entry.expect("a file").path())
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    };
    let held = files()
        .iter()
        .map(|path| held_by_another_program(path))
        .collect::<Vec<_>>();
    assert_eq!(held.len(), 2);
    let saved = app.stored();
    app.pick(0);

    app.setting("clearSaved").press();
    app.elapse(Duration::from_secs(4));
    let told = app.toasts().pop().expect("it says how it went");
    assert_eq!(told == "Message log cleared", !cfg!(windows), "{told}");
    app.restart();

    assert!(page(app, channel).is_empty());
    assert_eq!(drawn(app, 900), []);
    drop(held);
    for _ in 0..600 {
        if files().iter().all(|path| path.extension().is_none_or(|end| end != "next")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    for path in files() {
        let text = std::fs::read_to_string(&path).expect("nobody holds it");
        assert!(!text.contains("notes at"), "{}", path.display());
        assert!(!text.contains("example.org"), "{}", path.display());
    }
    app.restart_storing(&saved);
    assert!(page(app, channel).is_empty());
});
