use std::time::Duration;

use phoenix_runtime::{Chosen, Decoration, MenuTarget, MountSlot, Rendered, Tweak};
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

const CLEAR_HISTORY: &str = "Clear History";
const REMOVE_DELETED: &str = "Remove from View and Log";
const CLEAR_LOG: &str = "Clear Message Log";

fn edit_logged(app: &App, id: u64) -> Message {
    let message = Message::new(id).saying("first");
    app.gateway(Event::MessageCreate, &message);
    app.gateway(Event::MessageUpdate, &Message::new(id).saying("second"));
    assert!(!history(app, id).is_empty());
    message
}

scenario!(edits_are_not_recorded_while_their_switch_is_off, |app| {
    app.setting("MessageLogger").switch(true);
    app.setting("keepEdits").switch(false);
    let message = Message::new(900).saying("first");
    app.gateway(Event::MessageCreate, &message);
    app.gateway(Event::MessageUpdate, &Message::new(900).saying("second"));
    app.setting("keepEdits").switch(true);
    assert!(history(app, 900).is_empty());

    app.gateway(Event::MessageUpdate, &Message::new(900).saying("third"));
    let shown = format!("{:?}", history(app, 900));
    assert!(shown.contains("second") && !shown.contains("first"), "{shown}");
});

scenario!(remove_history_row_is_hidden_on_a_plain_message, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("nothing happened");
    app.gateway(Event::MessageCreate, &message);

    for label in [CLEAR_HISTORY, REMOVE_DELETED] {
        assert!(!app.action_labeled(label).shown_on(&message));
    }
    assert_eq!(app.hover_bar(&message), Vec::<String>::new());
});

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

scenario!(remove_history_drops_only_that_messages_edits, |app| {
    app.setting("MessageLogger").switch(true);
    let message = edit_logged(app, 900);
    let other = edit_logged(app, 901);
    let row = app.action_labeled(CLEAR_HISTORY);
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

scenario!(embed_only_bot_message_keeps_its_embed_after_a_restart, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = bot_message(app);
    let message = message.video("https://discord.com/blog/patch-notes", "Patch notes");

    let kept = kept_across_a_restart(app, &message, channel);

    assert_eq!(kept.titles(), ["Patch notes"]);
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(card_bot_message_keeps_its_body_after_a_restart, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = bot_message(app);
    let message = message.card("Daily reset in 2 hours").file("map.png");

    let kept = kept_across_a_restart(app, &message, channel);

    assert_eq!(kept.card(), ["Daily reset in 2 hours"]);
    assert_eq!(kept.files(), ["map.png"]);
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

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

scenario!(a_vouched_link_moved_to_another_message_is_dropped, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = linked_bot_message(app);
    kept_and_saved(app, &message);
    let other = Message::new(901)
        .in_server(app.server())
        .in_channel(channel)
        .saying("lunch at noon");
    kept_and_saved(app, &other);

    app.restart_storing(&app.stored().replace("lunch at noon", &format!("lunch at {NOTES}")));

    assert_eq!(ids(&page(app, channel)), [Some(900)]);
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

scenario!(a_bare_host_link_cannot_grow_a_tab_and_another_host, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = bot_message(app);
    let message = message
        .saying("see https://example.com")
        .link_button("Open", "https://example.com");
    kept_and_saved(app, &message);
    app.restart_storing(&app.stored());
    assert_eq!(ids(&page(app, channel)), [Some(900)]);

    app.restart_storing(&app.stored().replace(
        "\\\"url\\\":\\\"https://example.com\\\"",
        "\\\"url\\\":\\\"https://example.com\\\\t.evil.net/phish\\\"",
    ));

    assert!(page(app, channel).is_empty());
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

scenario!(old_history_is_vouched_once_the_book_is_full, |app| {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let busy = server.channel().id();
    let newer = (0..8_200_u64)
        .map(|at| {
            Message::new(5_000_000 + at)
                .in_server(server)
                .in_channel(busy)
                .from_bot()
                .saying(&format!("https://example.com/news/{at}"))
        })
        .collect::<Vec<_>>();
    let _: Vec<Received> = app.reads(Read::Messages { channel: busy }, &newer);
    let channel = server.channel().id();
    let old = Message::new(900)
        .in_server(server)
        .in_channel(channel)
        .saying(&format!("notes at {NOTES}"));
    let _: Vec<Received> = app.reads(Read::Messages { channel }, &[&old]);
    app.cache(&old);
    assert!(app.receive(Event::MessageDelete, &old).is_none());

    app.elapse(SAVE_WAIT);
    app.restart();

    let kept = page(app, channel);
    assert_eq!(ids(&kept), [Some(900)]);
    assert_eq!(kept[0].content(), format!("notes at {NOTES}"));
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

scenario!(turning_persistence_off_forgets_the_vouches, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, _) = linked_bot_message(app);
    kept_and_saved(app, &message);
    app.restart_storing(&app.stored());
    assert!(app.vouches_saved());

    app.setting("keepAcrossRestarts").switch(false);

    assert!(!app.vouches_saved());
});

scenario!(deleted_message_with_no_body_says_so, |app| {
    app.setting("MessageLogger").switch(true);
    let (message, channel) = bot_message(app);

    kept_across_a_restart(app, &message, channel);

    assert!(says_not_kept(app, 900), "{:?}", drawn(app, 900));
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

scenario!(a_changed_setting_shows_at_once, |app| {
    app.setting("MessageLogger").switch(true);
    edit_logged(app, 900);
    app.setting("keepEdits").switch(false);
    assert_eq!(history(app, 900), [""; 0]);

    let server = app.server();
    let channel = server.channel().muted().id();
    let muted = Message::new(901).in_server(server).in_channel(channel);
    delete_logged(app, &muted.saying("muted but logged"));
    app.setting("ignoreMuted").switch(true);
    assert!(!shows_deleted(app, 901));
    app.setting("ignoreMuted").switch(false);
    assert!(shows_deleted(app, 901));
});

scenario!(what_is_under_a_muted_or_ignored_channel_is_left_out, |app| {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let muted = server.channel().muted();
    let listed = server.channel();
    let places = [muted, listed].map(|category| {
        let channel = server.channel().under(category);
        [channel, server.channel().under(channel)]
    });
    let other = server.channel().under(server.channel());
    let mut next = 900;
    let mut kept = |channel: plugin_harness::Channel| {
        next += 1;
        let message = Message::new(next).in_server(server).in_channel(channel.id());
        app.gateway(Event::MessageCreate, &message);
        app.receive(Event::MessageDelete, &message).is_none()
    };
    assert!(places.concat().into_iter().all(&mut kept));

    app.setting("ignoreMuted").switch(true);
    assert_eq!(places.map(|at| at.map(&mut kept)), [[false; 2], [true; 2]]);

    app.setting("ignoreChannels").text(&listed.id().to_string());
    assert_eq!(places.map(|at| at.map(&mut kept)), [[false; 2]; 2]);
    assert!(kept(other));

    app.setting("ignoreMuted").switch(false);
    app.setting("ignoreChannels").text("");
    assert!(places.concat().into_iter().all(&mut kept));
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
    assert_eq!(button.label(), "Open Logs");

    button.press();

    assert_eq!(app.page().title(), "Message log");
    assert!(
        lists(app, "No deleted messages yet."),
        "{:?}",
        texts(app)
    );
});

scenario!(window_shows_a_card_message_text, |app| {
    both_on(app);
    let (message, _) = bot_message(app);
    let message = message.card("Daily reset in 2 hours");
    app.cache(&message);
    delete_logged(app, &message);

    open_log(app);

    let shown = texts(app);
    assert!(lists(app, "Daily reset in 2 hours"), "{shown:?}");
    assert!(!lists(app, "(no text)"), "{shown:?}");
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
    assert_eq!(page.buttons().iter().filter(|label| **label == "Delete Log").count(), 2);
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
    app.action_labeled("Message Logger").press_row(0, &kept);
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

scenario!(what_was_set_before_the_logger_came_on_counts, |app| {
    let server = app.server();
    let (muted, listed) = (server.channel().muted(), server.channel());
    let places = [muted, listed].map(|category| server.channel().under(category).id());
    app.setting("ignoreMuted").switch(true);
    app.setting("ignoreChannels").text(&listed.id().to_string());
    app.setting("MessageLogger").switch(true);
    for (id, channel) in (900..).zip(places) {
        let message = Message::new(id).in_server(server).in_channel(channel);
        app.gateway(Event::MessageCreate, &message);
        assert!(app.receive(Event::MessageDelete, &message).is_some(), "{id}");
    }
});

scenario!(a_ghost_ping_from_a_muted_channel_is_kept, |app| {
    both_on(app);
    let server = app.server();
    let channel = server.channel().muted().id();
    app.setting("ignoreMuted").switch(true);
    let mut next = 900;
    let mut kept = |mentions: serde_json::Value| {
        next += 1;
        let message = Message::new(next).in_server(server).in_channel(channel);
        let mut whole = serde_json::to_value(&message).unwrap();
        whole["mentions"] = mentions;
        app.event("MESSAGE_CREATE", &whole);
        app.receive(Event::MessageDelete, &message).is_none()
    };
    let me = serde_json::json!([{ "id": app.me().to_string(), "username": "me" }]);
    assert!(kept(me.clone()));
    assert!(!kept(serde_json::json!([])));

    app.setting("MessageLoggerEnhanced").switch(false);
    assert!(!kept(me));
});

scenario!(a_deleted_everyone_is_a_ghost_ping, |app| {
    both_on(app);
    for (id, everyone) in [(900, false), (902, true)] {
        let message = in_known_channel(app, id).saying(&format!("dinner {id}"));
        let mut whole = serde_json::to_value(&message).unwrap();
        whole["mention_everyone"] = everyone.into();
        app.event("MESSAGE_CREATE", &whole);
        assert!(app.receive(Event::MessageDelete, &message).is_none());
    }
    open_log(app);

    app.page().pick("ghost");

    assert!(lists(app, "dinner 902"), "{:?}", texts(app));
    assert!(!lists(app, "dinner 900"), "{:?}", texts(app));
});

scenario!(remove_takes_the_row_out_and_clears_the_red, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    open_log(app);
    assert!(lists(app, "see you tomorrow"), "{:?}", texts(app));

    press(app, "Delete Log");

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

    press(app, "Delete Log");

    assert!(!lists(app, "where are you"), "{:?}", texts(app));
    assert_eq!(app.requests(), []);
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

scenario!(delete_missed_elsewhere_comes_back_with_its_page, |app| {
    app.setting("MessageLogger").switch(true);
    let elsewhere = app.server().channel().id();
    open_channel(app);
    let message = Message::new(900).in_channel(elsewhere).saying("see you");
    app.gateway(Event::MessageCreate, &message);

    app.busy().gateway(Event::MessageDelete, &message);
    app.elapse(RESTORED);

    assert_eq!(ids(&app.took()), []);
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
    assert_eq!(ids(&page(app, elsewhere)), [Some(900)]);
});

scenario!(bulk_delete_during_a_busy_step_is_kept, |app| {
    app.setting("MessageLogger").switch(true);
    let channel = open_channel(app);
    for id in [900, 901] {
        app.gateway(
            Event::MessageCreate,
            &Message::new(id).in_channel(channel).saying("see you"),
        );
    }

    app.busy().change(Change::BulkDeleted {
        channel,
        messages: [900, 901],
    });

    for id in [900, 901] {
        assert!(shows_deleted(app, id), "{:?}", drawn(app, id));
    }
    app.elapse(RESTORED);
    assert_eq!(app.took().len(), 2);
});

scenario!(edit_during_a_busy_step_keeps_the_earlier_text_once, |app| {
    app.setting("MessageLogger").switch(true);
    let first = Message::new(900).saying("first").file("beach.png");
    app.gateway(Event::MessageCreate, &first);
    let second = Message::new(900).saying("second").edited(1);

    app.busy().gateway(Event::MessageUpdate, &second);

    let versions = history(app, 900).join("\n");
    assert_eq!(versions.matches("first").count(), 1, "{versions}");
    assert_eq!(versions.matches("beach.png").count(), 1, "{versions}");
    let shown = app.took();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].files(), ["beach.png"]);

    app.gateway(Event::MessageUpdate, &second);
    app.gateway(
        Event::MessageUpdate,
        &Message::new(900).saying("third").edited(2),
    );
    let versions = history(app, 900).join("\n");
    assert_eq!(versions.matches("first").count(), 1, "{versions}");
    assert_eq!(versions.matches("second").count(), 1, "{versions}");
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

scenario!(a_delete_that_overtakes_an_ignored_message_lets_it_go, |app| {
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900).from_bot();
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
    assert_ne!(drawn(app, 900), []);

    app.gateway(Event::MessageCreate, &message);

    assert_eq!(drawn(app, 900), []);
    assert_eq!(ids(&app.took()), [Some(900)], "Discord takes it down too");
    app.elapse(SAVE_WAIT);
    assert!(!app.stored().contains("see you tomorrow"));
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

scenario!(an_embed_that_arrives_later_reaches_the_kept_copy, |app| {
    app.setting("MessageLogger").switch(true);
    let plain = in_known_channel(app, 900);
    app.gateway(Event::MessageCreate, &plain);
    let carded = in_channel_of(&plain).embed();

    app.gateway(Event::MessageUpdate, &carded);
    assert!(app.receive(Event::MessageDelete, &carded).is_none());

    assert_eq!(history(app, 900), Vec::<String>::new());
    app.elapse(SAVE_WAIT);
    assert!(app.stored().contains("example.com"));
});

fn in_channel_of(message: &Message) -> Message {
    Message::new(900)
        .in_channel(message.channel())
        .saying("see you tomorrow")
}

scenario!(delete_missed_before_the_logger_goes_off_stays_deleted, |app| {
    app.setting("MessageLogger").switch(true);
    let channel = open_channel(app);
    let message = Message::new(900).in_channel(channel).saying("see you");
    app.gateway(Event::MessageCreate, &message);

    app.busy().gateway(Event::MessageDelete, &message);
    app.setting("MessageLogger").switch(false);
    app.elapse(RESTORED);

    assert!(app.took().iter().all(|event| event.content().is_empty()));
    assert_eq!(drawn(app, 900), []);
});

scenario!(delete_of_an_ignored_bot_missed_while_busy_goes_through, |app| {
    app.setting("MessageLogger").switch(true);
    let channel = open_channel(app);
    let message = Message::new(900).in_channel(channel).from_bot().saying("hi");
    app.gateway(Event::MessageCreate, &message);

    app.busy().gateway(Event::MessageDelete, &message);
    app.elapse(RESTORED);

    assert_eq!(ids(&app.took()), []);
    assert_eq!(drawn(app, 900), []);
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

scenario!(delete_is_kept_while_the_cache_cannot_be_read, |app| {
    let message = only_cached(app);
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    assert_eq!(ids(&app.took()), [], "the kept delete was let through");
    app.break_cache(false);
    app.elapse(LOOKED_AGAIN);

    assert_eq!(ids(&app.took()), []);
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
    assert!(export(app).contains("see you tomorrow"));
});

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

scenario!(what_happened_before_the_window_showed_reaches_the_log, |app| {
    app.setting("MessageLogger").switch(true);
    let server = app.server();
    let channel = server.channel().id();
    let at = |id| Message::new(id).in_server(server).in_channel(channel);
    for id in [900, 901, 902, 904] {
        app.cache(&at(id));
    }
    let mine = |text| at(904).by(app.me()).saying(text);
    app.start_before_the_window(|| {
        delete_logged(app, &at(900).saying("see you tomorrow"));
        app.gateway(Event::MessageCreate, &at(901).saying("before the edit"));
        app.gateway(Event::MessageUpdate, &at(901).saying("after the edit"));
        delete_logged(app, &at(902).by(app.me()).saying("my own"));
        app.gateway(Event::MessageCreate, &mine("my first words"));
        app.gateway(Event::MessageUpdate, &mine("my last words"));
        delete_logged(
            app,
            &Message::new(903).in_channel(77).saying("of another account"),
        );
        app.elapse(GAVE_UP);
        let _ = app.took();
    });
    app.elapse(LOOKED_AGAIN);

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
    assert_eq!(ids(&app.took()), [Some(902)], "my own message is let go");
    app.setting("ignoreSelf").switch(false);
    let log = export(app);
    for text in ["see you tomorrow", "before the edit"] {
        assert!(log.contains(text), "{text} in {log}");
    }
    for text in ["my own", "my first words", "of another account"] {
        assert!(!log.contains(text), "{text} in {log}");
    }
    app.elapse(SAVE_WAIT);
    assert!(app.stored().contains("see you tomorrow"));
    assert!(!app.stored().contains("of another account"));
});

scenario!(muted_channels_count_once_the_window_shows, |app| {
    app.setting("MessageLogger").switch(true);
    app.setting("ignoreMuted").switch(true);
    let server = app.server();
    let message = Message::new(900)
        .in_server(server)
        .in_channel(server.channel().muted().id())
        .saying("quiet");
    app.cache(&message);
    app.start_before_the_window(|| delete_logged(app, &message));
    app.elapse(LOOKED_AGAIN);

    assert_eq!(drawn(app, 900), []);
    assert!(!export(app).contains("quiet"));
});

scenario!(my_own_message_is_let_go_once_the_cache_reads_again, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900)
        .by(app.me())
        .in_channel(app.server().channel().id())
        .saying("mine");
    app.cache(&message);
    app.break_cache(true);
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    app.break_cache(false);
    app.elapse(LOOKED_AGAIN);

    assert_eq!(ids(&app.took()), [Some(900)]);
    assert_eq!(drawn(app, 900), []);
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

scenario!(delete_of_a_cached_message_missed_while_busy_comes_back, |app| {
    let message = only_cached(app);

    app.busy().gateway(Event::MessageDelete, &message);
    app.elapse(RESTORED);

    let back = app.took();
    assert_eq!(ids(&back), [Some(900)]);
    assert_eq!(back[0].content(), "see you tomorrow");
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(drawing_skipped_while_busy_is_asked_for_again, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you");
    app.gateway(Event::MessageCreate, &message);
    assert!(app.receive(Event::MessageDelete, &message).is_none());
    let before = app.redrawn(900);

    let busy = app.busy();
    assert!(!busy.draws(Decoration::MessageTime, 900));
    assert!(!busy.draws(Decoration::MessageTime, 900));
    assert_eq!(app.redrawn(900), before);
    drop(busy);

    assert_eq!(app.redrawn(900), before + 1);
    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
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

scenario!(missed_delete_is_saved_after_discord_dropped_its_row, |app| {
    let message = only_cached(app);
    app.gateway(Event::MessageCreate, &message);
    app.cache(
        &Message::new(901)
            .in_server(app.server())
            .in_channel(message.channel()),
    );
    app.uncache(&message);

    app.busy().gateway(Event::MessageDelete, &message);
    app.elapse(SAVE_WAIT);
    app.restart();

    assert!(shows_deleted(app, 900), "{:?}", drawn(app, 900));
});

scenario!(missed_delete_in_a_hidden_channel_is_never_saved, |app| {
    let message = only_cached(app);
    app.gateway(Event::MessageCreate, &message);
    app.uncache(&message);

    app.busy().gateway(Event::MessageDelete, &message);
    app.elapse(SAVE_WAIT);

    assert!(!app.stored().contains("see you tomorrow"));
});

scenario!(the_bar_offers_what_fits_the_message, |app| {
    app.setting("MessageLogger").switch(true);
    let edited = edit_logged(app, 900);
    let deleted = Message::new(901).saying("see you tomorrow");
    delete_logged(app, &deleted);

    assert_eq!(app.hover_bar(&edited), [CLEAR_HISTORY]);
    assert_eq!(app.hover_bar(&deleted), [REMOVE_DELETED]);
});

scenario!(clearing_takes_every_version_and_says_nothing, |app| {
    app.setting("MessageLogger").switch(true);
    let message = edit_logged(app, 900);
    app.gateway(Event::MessageUpdate, &Message::new(900).saying("third"));
    assert_eq!(history(app, 900)[0].lines().count(), 2);

    app.hover_button(CLEAR_HISTORY).unwrap().press(&message);

    assert_eq!(history(app, 900), Vec::<String>::new());
    assert_eq!(app.toasts(), [""; 0]);
});

scenario!(clearing_takes_the_removed_file_off_the_message, |app| {
    app.setting("MessageLogger").switch(true);
    let photos = Message::new(900).saying("photos").file("beach.png");
    app.gateway(Event::MessageCreate, &photos.file("hotel.png"));
    let left = Message::new(900).saying("photos").file("beach.png");
    app.gateway(Event::MessageUpdate, &left);
    assert_eq!(app.took()[0].files(), ["beach.png", "hotel.png"]);

    app.hover_button(CLEAR_HISTORY).unwrap().press(&left);

    let last = app.took().pop().expect("Discord hears of the files left");
    assert_eq!(last.files(), ["beach.png"]);
    assert_eq!(app.toasts(), [""; 0]);
});

scenario!(removing_a_deleted_message_says_nothing, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    delete_logged(app, &message);

    app.hover_button(REMOVE_DELETED).unwrap().press(&message);

    assert!(!shows_deleted(app, 900));
    assert_eq!(app.toasts(), [""; 0]);
    assert_eq!(app.requests(), []);
});

scenario!(only_deleted_messages_lose_discords_commands_and_colors, |app| {
    app.setting("MessageLogger").switch(true);
    edit_logged(app, 900);
    delete_logged(app, &Message::new(901).saying("see you tomorrow"));

    for place in [Decoration::MessageToolbar, Decoration::MessageMedia] {
        assert_eq!(app.decorations(place, 900).len(), 0);
        assert_eq!(app.decorations(place, 901).len(), 1);
    }
});

scenario!(without_the_new_places_the_menu_and_the_header_do, |app| {
    for place in ["message-time", "message-toolbar", "message-media"] {
        app.refuse(place);
    }
    for tag in 0..64 {
        app.refuse(&format!("hover-action-{tag}"));
        app.refuse(&format!("edited-action-{tag}"));
    }
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    delete_logged(app, &message);

    let header = app.decorations(Decoration::MessageHeader, 900);
    assert!(header[0].text().starts_with("deleted "), "{header:?}");
    assert!(app.hover_button(REMOVE_DELETED).is_none());
    assert!(app.action_labeled(REMOVE_DELETED).shown_on(&message));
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

scenario!(clearing_a_dm_from_the_menu_on_the_person, |app| {
    app.setting("MessageLogger").switch(true);
    let (friend, stranger) = (app.user(), app.user());
    let dm = app.dm_with(friend);
    let message = Message::new(900)
        .in_channel(dm.id())
        .saying("see you tomorrow");
    delete_logged(app, &message);
    let row = app.menu_row(MenuTarget::User, CLEAR_LOG);
    app.elapse(SAVE_WAIT);
    assert!(row.shown_on(friend.id()));
    assert!(!row.shown_on(stranger.id()));

    row.press(friend.id());

    assert_eq!(drawn(app, 900), []);
    assert!(!row.shown_on(friend.id()));
});

fn known_places(app: &App) -> (plugin_harness::Server, u64) {
    let server = app.server();
    let (id, room) = (server.id(), server.channel().id());
    app.store(
        "guilds",
        &format!("{id:020}"),
        &serde_json::json!({
            "properties": { "name": "Birds", "icon": null, "banner": null },
            "roles": [
                { "id": id.to_string(), "name": "@everyone", "permissions": "1024" },
                { "id": "77", "name": "Mods", "permissions": "0" },
            ],
            "member_count": 3,
            "joined_at_ms": 0,
        }),
    );
    app.store(
        "members",
        &format!("{id:020}:{:020}", app.me()),
        &serde_json::json!({ "roles": [] }),
    );
    app.store(
        "channels",
        &format!("{id:020}:{room:020}"),
        &serde_json::json!({ "id": room.to_string(), "guild_id": id.to_string(), "name": "plans" }),
    );
    (server, room)
}

scenario!(a_channel_the_account_cannot_see_stays_unnamed, |app| {
    const HIDDEN: u64 = 602;
    const THREAD: u64 = 603;
    const LOST: u64 = 604;
    both_on(app);
    let (server, room) = known_places(app);
    let id = server.id();
    let hide = |channel: u64, more: &serde_json::Value| {
        let mut row = serde_json::json!({ "id": channel.to_string(), "name": "secret" });
        row.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        app.store("channels", &format!("{id:020}:{channel:020}"), &row);
    };
    hide(
        HIDDEN,
        &serde_json::json!({
            "type": 0,
            "permission_overwrites":
                [{ "id": id.to_string(), "type": 0, "allow": "0", "deny": "1024" }],
        }),
    );
    hide(
        THREAD,
        &serde_json::json!({ "type": 11, "parent_id": HIDDEN.to_string() }),
    );
    hide(LOST, &serde_json::json!({ "type": 11, "parent_id": "605" }));
    let message = Message::new(900).in_server(server).in_channel(room).saying(&format!(
        "<#{room}> not <#{HIDDEN}>, <#{THREAD}> or <#{LOST}>"
    ));
    app.cache(&message);
    delete_logged(app, &message);

    open_log(app);

    let shown = texts(app);
    assert!(lists(app, "#plans not #unknown, #unknown or #unknown"), "{shown:?}");
    assert!(!lists(app, "secret"), "{shown:?}");
});

scenario!(the_log_names_channels_and_roles_from_the_cache, |app| {
    both_on(app);
    let (server, room) = known_places(app);
    let message = Message::new(900)
        .in_server(server)
        .in_channel(room)
        .saying(&format!("<#{room}> and <#5> for <@&77>, not <@&78>"));
    app.cache(&message);
    delete_logged(app, &message);

    open_log(app);

    let shown = texts(app);
    assert!(lists(app, "#plans and #unknown for @Mods, not @deleted-role"), "{shown:?}");
    assert!(lists(app, "#plans in Birds"), "{shown:?}");
    app.page().type_text(0, "server:birds");
    assert!(lists(app, "@Mods"), "{:?}", texts(app));
    app.page().type_text(0, "server:fish");
    assert!(!lists(app, "@Mods"), "{:?}", texts(app));
    assert_eq!(app.requests(), []);
});

scenario!(a_role_of_a_server_that_is_gone_is_unknown_and_not_deleted, |app| {
    const GONE: u64 = 600;
    const ROOM: u64 = 601;
    both_on(app);
    app.store(
        "channels",
        &format!("{GONE:020}:{ROOM:020}"),
        &serde_json::json!({ "id": ROOM.to_string(), "guild_id": GONE.to_string() }),
    );
    let message = Message::new(900).in_channel(ROOM).saying("for <@&77>");
    app.cache(&message);
    let mut json = serde_json::to_value(&message).expect("a message is JSON");
    json["guild_id"] = serde_json::json!(GONE.to_string());
    app.event("MESSAGE_CREATE", &json);
    assert!(app.receive(Event::MessageDelete, &message).is_none());

    open_log(app);

    assert!(lists(app, "for @unknown-role"), "{:?}", texts(app));
});

const EDIT_HISTORY: &str = "Edit History";

scenario!(the_edited_mark_opens_a_tab_per_version, |app| {
    app.setting("MessageLogger").switch(true);
    let message = edit_logged(app, 900);

    app.action_labeled(EDIT_HISTORY).press(&message);

    let page = app.page();
    assert_eq!(page.buttons().len(), 2);
    assert_eq!(page.texts(), ["second"]);

    page.press(0);
    assert_eq!(app.page().texts(), ["first"]);
    app.page().press(1);
    assert_eq!(app.page().texts(), ["second"]);
});

scenario!(earlier_versions_name_channels_too, |app| {
    app.setting("MessageLogger").switch(true);
    let (server, room) = known_places(app);
    let message = || Message::new(900).in_server(server).in_channel(room);
    let first = message().saying(&format!("see <#{room}>"));
    app.gateway(Event::MessageCreate, &first);
    app.gateway(Event::MessageUpdate, &message().saying("see below"));

    app.action_labeled(EDIT_HISTORY).press(&first);
    app.page().press(0);

    assert_eq!(app.page().texts(), ["see #plans"]);
    assert_eq!(app.requests(), []);
});

scenario!(a_version_from_before_the_log_is_named_as_missing, |app| {
    app.setting("MessageLogger").switch(true);
    let first = Message::new(900).saying("second").edited(1);
    app.gateway(Event::MessageCreate, &first);
    app.gateway(
        Event::MessageUpdate,
        &Message::new(900).saying("third").edited(2),
    );

    app.action_labeled(EDIT_HISTORY).press(&first);

    let page = app.page();
    assert_eq!(page.buttons().len(), 3);
    assert_eq!(page.disabled().len(), 1);
    assert_eq!(page.texts(), ["The first version was not logged", "third"]);
});

scenario!(the_edited_mark_of_an_unlogged_message_opens_nothing, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("second").edited(1);
    app.gateway(Event::MessageCreate, &message);

    app.action_labeled(EDIT_HISTORY).press(&message);

    assert!(!app.page_open());
    assert_eq!(app.toasts(), ["No earlier version of this message was logged"]);
});

fn edited(app: &App, id: u64, old: &str, new: &str) -> Message {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(id).saying(old);
    app.gateway(Event::MessageCreate, &message);
    app.gateway(Event::MessageUpdate, &Message::new(id).saying(new));
    message
}

scenario!(an_edit_shows_what_changed_when_asked_for, |app| {
    let message = edited(app, 900, "see you at nine", "see you at ten");
    let shown = || history(app, 900).join("\n");
    let whole = "see you at nine (edited ";
    assert!(shown().starts_with(whole), "{}", shown());

    app.setting("showEditDiffs").switch(true);
    let marked = "see you at ~~nine~~ __ten__ (edited ";
    assert!(shown().starts_with(marked), "{}", shown());

    app.setting("separatedDiffs").switch(true);
    assert!(
        shown().starts_with("see you at ~~nine~~ (edited "),
        "{}",
        shown()
    );
    assert!(shown().ends_with("\nsee you at __ten__"), "{}", shown());

    let (off, on) = ("Disable Diff View", "Enable Diff View");
    assert!(!app.action_labeled(on).shown_on(&message));
    app.action_labeled(off).press(&message);
    assert!(shown().starts_with(whole), "{}", shown());
    assert!(!app.action_labeled(off).shown_on(&message));
    app.action_labeled(on).press(&message);
    assert!(shown().ends_with("\nsee you at __ten__"), "{}", shown());
});

scenario!(every_edit_is_compared_with_the_next, |app| {
    edited(app, 900, "one cat", "two cats");
    app.gateway(
        Event::MessageUpdate,
        &Message::new(900).saying("**two** cats"),
    );
    app.setting("showEditDiffs").switch(true);

    let shown = history(app, 900).join("\n");
    let lines = shown.lines().collect::<Vec<_>>();
    assert!(
        lines[0].starts_with("~~one cat~~ __two cats__ (edited "),
        "{shown}"
    );
    assert!(
        lines[1].starts_with("two cats (edited "),
        "formatting is left alone: {shown}"
    );
});

scenario!(the_edit_history_colors_what_changed, |app| {
    app.setting("showEditDiffs").switch(true);
    let message = edited(app, 900, "first", "second");

    app.action_labeled(EDIT_HISTORY).press(&message);

    assert_eq!(app.page().texts(), ["second"]);
    app.page().press(0);
    assert_eq!(app.page().texts(), ["first", " ", "second"]);
    app.page().press(1);
    assert_eq!(app.page().texts(), ["second"]);
});

scenario!(without_inline_edits_the_mark_still_opens_them, |app| {
    app.setting("inlineEdits").switch(false);
    let message = edited(app, 900, "first", "second");
    assert!(history(app, 900).is_empty());

    app.action_labeled(EDIT_HISTORY).press(&message);
    assert_eq!(app.page().buttons().len(), 2);

    app.setting("inlineEdits").switch(true);
    assert!(!history(app, 900).is_empty());
});

scenario!(your_own_edits_can_be_left_out, |app| {
    app.setting("ignoreSelf").switch(false);
    app.setting("ignoreSelfEdits").switch(true);
    app.setting("MessageLogger").switch(true);
    let mine = |text| Message::new(900).by(app.me()).saying(text);
    let hers = |text| Message::new(901).by(77).saying(text);
    for message in [mine("first"), hers("first")] {
        app.gateway(Event::MessageCreate, &message);
    }
    for message in [mine("second"), hers("second")] {
        app.gateway(Event::MessageUpdate, &message);
    }
    assert!(history(app, 900).is_empty());
    assert!(!history(app, 901).is_empty());

    assert!(app.receive(Event::MessageDelete, &mine("second")).is_none());
    assert!(shows_deleted(app, 900), "what you delete is still kept");
});

const PLAIN: Option<u32> = None;

fn text_tint(app: &App, id: u64) -> Option<u32> {
    drawn(app, id).iter().find_map(|rendered| rendered.tint)
}

scenario!(the_look_of_deleted_messages_can_be_picked, |app| {
    app.setting("MessageLogger").switch(true);
    delete_logged(app, &Message::new(900).saying("see you tomorrow"));
    let look = |place| {
        app.decorations(place, 900)
            .iter()
            .find_map(|rendered| rendered.tint)
    };
    assert_eq!(text_tint(app, 900), Some(RED));

    app.setting("deleteStyle").pick("overlay");
    assert_eq!(text_tint(app, 900), PLAIN);
    assert_eq!(look(Decoration::MessageRow), Some(0x26F0_4747));

    app.setting("deleteStyle").pick("text");
    assert_eq!(text_tint(app, 900), PLAIN);
    assert_eq!(look(Decoration::MessageText), Some(RED));
    assert_eq!(look(Decoration::MessageRow), PLAIN);
});

scenario!(the_highlight_of_one_message_can_be_turned_off, |app| {
    app.setting("MessageLogger").switch(true);
    let message = Message::new(900).saying("see you tomorrow");
    delete_logged(app, &message);
    delete_logged(app, &Message::new(901).saying("lunch at noon"));
    let row = app.action_labeled("Toggle Deleted Highlight");
    assert!(row.shown_on(&message));

    row.press(&message);
    assert_eq!(text_tint(app, 900), PLAIN);
    assert_eq!(text_tint(app, 901), Some(RED));
    row.press(&message);
    assert_eq!(text_tint(app, 900), Some(RED));
});

scenario!(deleted_messages_fold_when_asked, |app| {
    app.setting("MessageLogger").switch(true);
    let message = in_known_channel(app, 900);
    delete_logged(app, &message);
    assert!(!app.tweaks().contains(&Tweak::FoldMessage(900)));

    app.setting("collapseDeleted").switch(true);
    assert!(app.tweaks().contains(&Tweak::FoldMessage(900)));
    assert_eq!(app.took().len(), 1, "the list only looks again after an update");

    let other = in_known_channel(app, 901);
    delete_logged(app, &other);
    assert!(app.tweaks().contains(&Tweak::FoldMessage(901)));

    app.action_labeled(REMOVE_DELETED).press(&message);
    assert!(!app.tweaks().contains(&Tweak::FoldMessage(900)));
    app.setting("collapseDeleted").switch(false);
    assert!(!app.tweaks().contains(&Tweak::FoldMessage(901)));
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

scenario!(the_filter_takes_the_keys_of_the_original, |app| {
    let (first, _) = two_logged(app);
    open_log(app);
    let channel = first.channel();
    for (filter, tomorrow, lunch) in [
        (format!("channel:{channel}"), true, false),
        (format!("!in:{channel}"), false, true),
        ("message:901".to_owned(), false, true),
        ("has:attachment".to_owned(), false, true),
        ("user:nobody-of-that-name".to_owned(), false, false),
        ("before:2015-02-01".to_owned(), true, true),
        ("after:2015-02-01".to_owned(), false, false),
        ("near:2015-01-01 tomorrow".to_owned(), true, false),
    ] {
        app.page().type_text(0, &filter);
        assert_eq!(lists(app, "see you tomorrow"), tomorrow, "{filter}");
        assert_eq!(lists(app, "lunch at noon"), lunch, "{filter}");
    }
});

scenario!(the_order_can_be_turned_around_and_is_remembered, |app| {
    two_logged(app);
    let order = || {
        texts(app)
            .into_iter()
            .filter(|text| text == "see you tomorrow" || text == "lunch at noon")
            .collect::<Vec<_>>()
    };
    open_log(app);
    let newest = order();

    press(app, "Sort Oldest First");
    let oldest = order();
    assert_eq!(oldest, newest.into_iter().rev().collect::<Vec<_>>());

    open_log(app);
    assert_eq!(order(), oldest);
});

scenario!(clearing_what_is_visible_leaves_the_rest, |app| {
    two_logged(app);
    open_log(app);
    app.page().type_text(0, "lunch");
    app.pick(0);

    press(app, "Clear Visible Logs");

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

    press(app, "Jump To Message");
    assert!(!app.page_open());
    open_log(app);
    press(app, "Open user profile");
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

scenario!(more_on_a_row_copies_ids, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    open_log(app);
    app.pick(2);

    press(app, "More");

    assert_eq!(app.copied(), ["900"]);
    assert_eq!(app.toasts(), ["Copied Message ID"]);
});

scenario!(the_menus_open_the_log_of_one_thing, |app| {
    let (first, _) = two_logged(app);
    let row = app.menu_row(MenuTarget::Channel, "Message Logger");
    let labels = |id| {
        row.rows(id)
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(first.channel()), [
        "Open Logs",
        "Open Logs For Channel",
        "Ignore Channel",
        "Always Log Channel",
    ]);

    row.press_row(1, first.channel());

    assert_eq!(app.page().inputs(), [format!("channel:{}", first.channel())]);
    assert!(lists(app, "see you tomorrow"), "{:?}", texts(app));
    assert!(!lists(app, "lunch at noon"), "{:?}", texts(app));

    row.press_row(2, first.channel());
    assert_eq!(labels(first.channel())[2], "Stop Ignoring Channel");
    assert!(!shows_deleted(app, 900));
    row.press_row(3, first.channel());
    assert_eq!(labels(first.channel())[2..], [
        "Ignore Channel",
        "Stop Always Logging Channel",
    ]);
    assert!(shows_deleted(app, 900));

    app.action_labeled("Message Logger").press_row(2, &first);
    assert_eq!(app.page().inputs(), [format!("channel:{}", first.channel())]);
});

scenario!(an_always_logged_channel_keeps_its_bots, |app| {
    both_on(app);
    let server = app.server();
    let bot = |id, channel| {
        Message::new(id)
            .in_server(server)
            .in_channel(channel)
            .from_bot()
            .saying("beep")
    };
    let (listed, other) = (server.channel().id(), server.channel().id());
    app.setting("whitelistedIds").text(&listed.to_string());
    for message in [bot(900, listed), bot(901, other)] {
        app.gateway(Event::MessageCreate, &message);
        let _ = app.receive(Event::MessageDelete, &message);
    }

    assert!(shows_deleted(app, 900));
    assert!(!shows_deleted(app, 901));

    app.setting("blacklistedIds").text(&listed.to_string());
    assert!(!shows_deleted(app, 900), "never logged wins");
});

scenario!(the_log_button_can_be_hidden, |app| {
    both_on(app);
    assert!(header_button());
    app.setting("showLogsButton").switch(false);
    assert!(!header_button());
    app.setting("showLogsButton").switch(true);
    assert!(header_button());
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

scenario!(a_right_click_on_a_row_offers_what_more_does, |app| {
    both_on(app);
    delete_logged(app, &in_known_channel(app, 900));
    open_log(app);
    app.pick(2);

    app.page().right_press_part(0);

    assert_eq!(app.copied(), ["900"]);
    assert_eq!(app.toasts(), ["Copied Message ID"]);
});

scenario!(server_emoji_in_the_log_are_pictures, |app| {
    both_on(app);
    delete_logged(
        app,
        &in_known_channel(app, 900).saying("look <:cat:42> and <a:dog:43>"),
    );
    open_log(app);

    let page = app.page();
    let images = page.images();
    for wanted in ["emojis/42.png?size=44", "emojis/43.gif?size=44"] {
        assert!(
            images.iter().any(|url| url.ends_with(wanted)),
            "{wanted} in {images:?}"
        );
    }
    let texts = page.texts();
    assert!(
        texts.contains(&"look ") && texts.contains(&"and "),
        "{texts:?}"
    );
    assert_eq!(app.requests(), []);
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
