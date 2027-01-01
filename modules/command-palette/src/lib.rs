mod jump;
mod keys;
mod switcher;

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

plumecord_sdk::fields!(crate::sunbird::plugin);

const KEEP_CHANNEL: &str = "keep-channel";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    JumpToTop,
    FirstMessage,
    LastMessage,
    FirstByPerson,
    LastByPerson,
    MyLast,
}

#[expect(
    dead_code,
    reason = "a button, row or switch stays while its toggle holds it"
)]
enum Held {
    Arrow(Arrow),
    Rows(Rows),
    Channel(Switch),
    Switcher,
    Keys,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static CHATS: RefCell<Option<Switch>> = const { RefCell::new(None) };
    static KEYS: RefCell<Vec<Switch>> = const { RefCell::new(Vec::new()) };
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::JumpToTop => jump::arrow().map(Held::Arrow),
        Toggle::JumpTo => jump::rows().map(Held::Rows),
        Toggle::LastActive => jump::mine().map(Held::Rows),
        Toggle::RecentDMSwitcher => switcher::hold()
            .map(|_| Held::Switcher)
            .map_err(Unavailable),
        Toggle::OwnShortcuts => keys::found().map(|()| Held::Keys).map_err(Unavailable),
        Toggle::KeepCurrentChannel => take(KEEP_CHANNEL).map(Held::Channel).map_err(|_| {
            "The open channel was not found in this Discord version, so it starts on Friends".into()
        }),
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    let is_on = |toggle| SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle));
    let chats = is_on(Toggle::RecentDMSwitcher)
        .then(switcher::hold)
        .and_then(Result::ok);
    drop(CHATS.replace(chats));
    let own = if is_on(Toggle::OwnShortcuts) {
        keys::chosen()
    } else {
        Vec::new()
    };
    drop(KEYS.replace(own));
    status
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(switcher::settings().into_iter().chain(keys::settings()).collect());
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
                Hook::MyLast => jump::go_to_mine(channel).await,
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
