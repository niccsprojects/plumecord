use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::entities::Message;
use sunbird::plugin::settings::Value;
use sunbird::plugin::ui::{Action, toast};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

const LETTERS: &str = "countLetters";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Count,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Action>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Action, Unavailable> {
    match toggle {
        Toggle::ExampleModule => rows::message(Hook::Count, "Count Words", "ClipboardList"),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

fn counted(number: usize, one: &str) -> String {
    format!("{number} {one}{}", if number == 1 { "" } else { "s" })
}

fn count(text: &str, letters: bool) -> String {
    let words = counted(text.split_whitespace().count(), "word");
    if !letters {
        return words;
    }
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    format!("{words}, {}", counted(letters, "letter"))
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(vec![fields::switch(
                LETTERS,
                "Count letters too",
                "Shown after the words",
                false,
            )]);
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        fn action_visible(_tag: Hook, message: &Message) -> bool {
            message.content().is_some_and(|text| !text.trim().is_empty())
        }

        async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
            let text = message.content().unwrap_or_default();
            toast(&count(&text, fields::is_on(LETTERS)));
        }
    }
}
