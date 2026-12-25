use std::time::Duration;

use phoenix_runtime::{CommandOutcome, Tweak};
use plugin_harness::{App, scenario};
use serde_json::json;

const LIST: &str = "tagsList";

fn on(app: &App) {
    app.setting("CustomCommands").switch(true);
}

fn create(app: &App, name: &str, message: &str) {
    assert!(matches!(
        app.command("tags", "create"),
        CommandOutcome::Nothing
    ));
    app.page().type_text(0, name);
    app.page().type_text(1, message);
    press(app, "Create");
}

fn press(app: &App, label: &str) {
    let page = app.page();
    let at = page
        .buttons()
        .iter()
        .position(|button| *button == label)
        .unwrap_or_else(|| panic!("no {label} in {:?}", page.buttons()));
    page.press(at);
}

fn sent(app: &App, name: &str, typed: &str) -> String {
    match app.command(name, typed) {
        CommandOutcome::Send(text) => text,
        CommandOutcome::Nothing => panic!("/{name} sent nothing"),
    }
}

fn shown(app: &App, name: &str, typed: &str) -> Vec<String> {
    let _ = app.took();
    assert!(matches!(app.command(name, typed), CommandOutcome::Nothing));
    app.took()
        .iter()
        .map(|message| message.content().to_owned())
        .collect()
}

fn names(app: &App) -> Vec<String> {
    app.setting_page(LIST)
        .expect("the list is in the settings")
        .texts()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

scenario!(nothing_is_there_while_it_is_off, |app| {
    assert!(app.setting_page(LIST).is_none());
    on(app);
    assert!(app.setting_page(LIST).is_some());
    app.setting("CustomCommands").switch(false);
    assert!(app.setting_page(LIST).is_none());
});

scenario!(a_tag_becomes_a_command_that_sends_its_text, |app| {
    on(app);
    create(app, "greet", "Hello {{user}}! I am {{mood = great}}.\\nBye");
    assert!(!app.page_open(), "saving closes the window");
    assert_eq!(sent(app, "greet", "Ada"), "Hello Ada! I am great.\nBye");
    assert_eq!(
        sent(app, "greet", "Ada tired"),
        "Hello Ada! I am tired.\nBye"
    );
    assert_eq!(names(app), ["greet"]);
    assert!(
        app.requests().is_empty(),
        "Discord sends it, not the module"
    );
});

scenario!(ephemeral_keeps_the_answer_to_yourself, |app| {
    let _ = app.dm().open();
    on(app);
    create(app, "greet", "Hello https://example.org");
    assert_eq!(shown(app, "greet", "true"), ["Hello https://example.org"]);
    assert_eq!(sent(app, "greet", "false"), "Hello https://example.org");
    assert!(app.toasts().is_empty());
});

scenario!(the_window_says_what_it_will_not_save, |app| {
    on(app);
    let _ = app.command("tags", "create");
    assert_eq!(app.page().title(), "Create New Tag");
    assert_eq!(app.page().disabled(), ["Create"]);
    app.page().type_text(0, "Good Morning");
    app.page().type_text(1, "Hi {{user}} {{mood = great}}");
    let page = app.page();
    assert!(page.disabled().is_empty());
    let texts = page.texts();
    for text in [
        "Detected Arguments",
        "user",
        "mood (default: great)",
        "The command will be /good-morning",
    ] {
        assert!(texts.contains(&text), "{text} is not in {texts:?}");
    }
    app.page().type_text(1, "{{ephemeral}}");
    assert_eq!(app.page().disabled(), ["Create"]);
    press(app, "Cancel");
    assert!(!app.page_open());
    assert!(names(app).is_empty());
});

scenario!(the_guide_opens_and_closes, |app| {
    on(app);
    let _ = app.command("tags", "create");
    let before = app.page().texts().len();
    press(app, "View Arguments guide");
    assert!(app.page().texts().len() > before);
    press(app, "View Arguments guide");
    assert_eq!(app.page().texts().len(), before);
});

scenario!(an_answer_without_a_chat_is_a_toast, |app| {
    on(app);
    assert!(shown(app, "tags", "list").is_empty());
    assert_eq!(
        app.toasts(),
        ["There are no tags yet, use /tags create to make one"]
    );
    create(app, "a", "one");
    let _ = shown(app, "tags", "list");
    let _ = shown(app, "tags", "delete c");
    let _ = shown(app, "tags", "delete a");
    assert_eq!(
        app.toasts()[1..],
        [
            "a: one",
            "A tag with the name c does not exist",
            "Deleted the tag a"
        ]
    );
});

scenario!(of_four_accounts_only_the_open_one_gets_the_answer, |app| {
    let _ = app.dm().open();
    on(app);
    for account in [2, 0, 3, 1] {
        app.events_of(account);
        let _ = app.took();
    }
    let _ = app.command("tags", "list");
    for account in [1, 2, 3] {
        app.events_of(account);
        assert!(app.took().is_empty(), "account {account} is not open");
    }
    app.events_of(0);
    assert_eq!(app.took().len(), 1);
    assert!(app.toasts().is_empty());
});

scenario!(an_answer_waits_for_the_open_account, |app| {
    let _ = app.dm().open();
    on(app);
    app.events_of(1);
    let _ = app.took();
    let _ = app.command("tags", "list");
    app.elapse(Duration::from_secs(1));
    assert!(app.took().is_empty(), "it went to an account that is not open");
    app.events_of(0);
    let _ = app.took();
    app.elapse(Duration::from_secs(1));
    assert_eq!(app.took().len(), 1);
    app.elapse(Duration::from_secs(10));
    assert!(app.toasts().is_empty());
});

scenario!(an_answer_is_a_toast_when_the_open_account_stays_unknown, |app| {
    let _ = app.dm().open();
    on(app);
    app.events_of(1);
    let _ = app.took();
    let _ = app.command("tags", "list");
    assert!(app.toasts().is_empty());
    app.elapse(Duration::from_secs(10));
    assert_eq!(
        app.toasts(),
        ["There are no tags yet, use /tags create to make one"]
    );
    app.events_of(0);
    assert!(app.took().is_empty());
});

scenario!(the_list_answers_in_the_chat, |app| {
    let _ = app.dm().open();
    on(app);
    let none = shown(app, "tags", "list");
    assert!(none[0].contains("no tags yet"), "{none:?}");
    create(app, "a", "one");
    create(app, "b", "two");
    assert_eq!(shown(app, "tags", "list"), ["`a`: one\n`b`: two"]);

    let missing = shown(app, "tags", "delete c");
    assert!(missing[0].contains("does not exist"), "{missing:?}");
    assert_eq!(shown(app, "tags", "delete a"), ["Deleted the tag **a**"]);
    assert_eq!(shown(app, "tags", "list"), ["`b`: two"]);
});

scenario!(answers_only_you_see_are_taken_down, |app| {
    let _ = app.dm().open();
    on(app);
    let ids = |app: &App| {
        app.took()
            .iter()
            .filter_map(plugin_harness::Received::id)
            .collect::<Vec<_>>()
    };
    let _ = app.took();
    let _ = app.command("tags", "list");
    let shown = ids(app);
    assert_eq!(shown.len(), 1);
    app.restart();
    assert_eq!(ids(app), shown, "the next start deletes it");
    app.setting("CustomCommands").switch(false);
    assert_eq!(ids(app), shown);
    app.setting("CustomCommands").switch(true);
    assert!(ids(app).is_empty());
});

scenario!(an_answer_names_the_server_it_is_in, |app| {
    on(app);
    let servers = || {
        let _ = app.took();
        let _ = app.command("tags", "list");
        app.took()
            .iter()
            .map(plugin_harness::Received::server)
            .collect::<Vec<_>>()
    };
    let server = app.server();
    let _ = server.channel().open();
    assert_eq!(servers(), [Some(server.id())]);
    let _ = app.dm().open();
    assert_eq!(servers(), [None]);
});

scenario!(the_settings_edit_and_delete, |app| {
    on(app);
    create(app, "a", "one");
    create(app, "b", "two");
    let list = || app.setting_page(LIST).unwrap();
    assert_eq!(
        list().buttons(),
        [
            "Edit Tag",
            "Delete Tag",
            "Edit Tag",
            "Delete Tag",
            "Create Tag"
        ]
    );
    list().press(0);
    assert_eq!(app.page().title(), "Edit Tag");
    assert_eq!(app.page().inputs(), ["a", "one"]);
    app.page().type_text(0, "c");
    press(app, "Save");
    assert_eq!(names(app), ["b", "c"]);
    assert_eq!(sent(app, "c", ""), "one");

    list().press(1);
    assert_eq!(names(app), ["c"]);
    list().press(2);
    assert_eq!(app.page().title(), "Create New Tag");
});

scenario!(tags_survive_a_restart, |app| {
    on(app);
    create(app, "greet", "hi");
    app.restart();
    assert_eq!(sent(app, "greet", ""), "hi");
    assert_eq!(names(app), ["greet"]);
});

scenario!(unreadable_tags_are_left_alone, |app| {
    on(app);
    create(app, "greet", "hi");
    let broken = app.stored().replace("\"message\"", "\"massage\"");
    app.restart_storing(&broken);
    assert!(names(app).is_empty());
    create(app, "other", "yo");
    assert_eq!(
        app.toasts(),
        ["Your saved tags could not be read, so nothing was changed"]
    );
    assert!(app.stored().contains("massage"));
});

scenario!(tags_from_vencord_come_once, |app| {
    on(app);
    create(app, "greet", "mine");
    let tags = json!({
        "greet": { "name": "greet", "message": "theirs" },
        "bye": { "name": "bye", "message": "Bye {{user}}" },
        "shrug": { "name": "shrug", "message": "no" },
    });
    app.setting(LIST).text(&tags.to_string());
    assert_eq!(names(app), ["greet", "bye"]);
    assert_eq!(sent(app, "greet", ""), "mine");
    assert_eq!(sent(app, "bye", "Ada"), "Bye Ada");
    assert_eq!(app.toasts().len(), 1);

    app.setting_page(LIST).unwrap().press(3);
    assert_eq!(names(app), ["greet"]);
    app.restart();
    assert_eq!(names(app), ["greet"]);
});

scenario!(the_count_follows_its_colors, |app| {
    app.setting("colorEffects").switch(false);
    assert_eq!(app.tweaks(), []);
    app.setting("CharacterCounter").switch(true);
    assert_eq!(app.tweaks(), [Tweak::CharacterCount(false)]);
    app.setting("colorEffects").switch(true);
    assert_eq!(app.tweaks(), [Tweak::CharacterCount(true)]);
    app.setting("CharacterCounter").switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_count_that_was_not_found_leaves_commands_on, |app| {
    app.refuse("character-count");
    app.setting("CharacterCounter").switch(true);
    on(app);
    assert_eq!(app.tweaks(), []);
    assert!(app.running());
    assert!(
        app.stored()
            .contains("the character count was not found in this Discord version")
    );
    create(app, "hello", "world");
    assert_eq!(sent(app, "hello", ""), "world");
});
