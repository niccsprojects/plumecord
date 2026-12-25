mod jump;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::entities::Message;
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::MenuTarget;

use jump::{Arrow, End, Rows};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const KEEP_CHANNEL: &str = "keep-channel";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    JumpToTop,
    FirstMessage,
    LastMessage,
    FirstByPerson,
    LastByPerson,
}

#[expect(
    dead_code,
    reason = "a button, row or switch stays while its toggle holds it"
)]
enum Held {
    Arrow(Arrow),
    Rows(Rows),
    Channel(Switch),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::JumpToTop => jump::arrow().map(Held::Arrow),
        Toggle::JumpTo => jump::rows().map(Held::Rows),
        Toggle::KeepCurrentChannel => take(KEEP_CHANNEL).map(Held::Channel).map_err(|_| {
            "The open channel was not found in this Discord version, so it starts on Friends".into()
        }),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(Vec::new());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn ui_event(tag: Hook, event: UiEvent, place: Place) {
            if let (Hook::JumpToTop, UiEvent::Press, Some(channel)) = (tag, event, place.channel) {
                jump::go(channel, End::First).await;
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, channel: u64) {
            match tag {
                Hook::FirstMessage => jump::go_from_menu(channel, End::First).await,
                Hook::LastMessage => jump::go_from_menu(channel, End::Last).await,
                _ => {}
            }
        }

        fn action_visible(_tag: Hook, message: &Message) -> bool {
            jump::is_in_server(message)
        }

        async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
            match tag {
                Hook::FirstByPerson => jump::go_by_author(message, End::First).await,
                Hook::LastByPerson => jump::go_by_author(message, End::Last).await,
                _ => {}
            }
        }
    }
}
