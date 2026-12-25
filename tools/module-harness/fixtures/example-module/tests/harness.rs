use phoenix_runtime::MenuTarget;
use plugin_harness::{Message, scenario};

const TOGGLE: &str = "ExampleModule";
const ROW: &str = "Count Words";

scenario!(the_row_is_there_only_while_the_toggle_is_on, |app| {
    assert!(!app.has_menu_row(MenuTarget::Message, ROW));

    app.setting(TOGGLE).switch(true);
    assert!(app.has_menu_row(MenuTarget::Message, ROW));

    app.setting(TOGGLE).switch(false);
    assert!(!app.has_menu_row(MenuTarget::Message, ROW));
});

scenario!(pressing_the_row_counts_the_message, |app| {
    app.setting(TOGGLE).switch(true);
    let row = app.action_labeled(ROW);
    row.press(&Message::new(1).saying("one two  three"));
    row.press(&Message::new(2).saying("hello"));

    app.setting("countLetters").switch(true);
    row.press(&Message::new(3).saying("it's 2 words"));

    assert_eq!(app.toasts(), ["3 words", "1 word", "3 words, 8 letters"]);
});

scenario!(a_message_without_text_has_no_row, |app| {
    app.setting(TOGGLE).switch(true);
    let row = app.action_labeled(ROW);
    assert!(row.shown_on(&Message::new(1).saying("hello")));
    assert!(!row.shown_on(&Message::new(2).file("cat.png")));
});
