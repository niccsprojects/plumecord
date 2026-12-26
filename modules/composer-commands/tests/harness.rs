use std::time::Duration;

use phoenix_runtime::CommandOutcome;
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
