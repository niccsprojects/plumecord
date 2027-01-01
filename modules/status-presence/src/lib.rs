mod activities;
mod games;
mod playing;
mod presets;
mod proto;
mod until;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::Value;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{MenuTarget, Rendered};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::times!(crate::sunbird::plugin);

plumecord_sdk::tags! {
    enum Hook {
        Presets,
        Window,
        Part,
        SaveCurrent,
        New,
        Back,
        Save,
        Delete,
        Text,
        TypedEmoji,
        RemoveEmoji,
        PickClear,
        OwnTime,
        GameWindow,
        Sessions,
        Presence,
        Listed,
        Members,
        Supplemental,
        Lists,
        Apps,
        ..Many
    }
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, ()>> = RefCell::new(Switchboard::new());
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn enable(toggle: Toggle) -> Result<(), Unavailable> {
    match toggle {
        Toggle::StatusPresets => presets::enable(),
        Toggle::IgnoreActivities => games::enable(),
        Toggle::BetterActivities => activities::enable(),
        Toggle::AutoDNDWhilePlaying => playing::enable(),
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    presets::sync();
    games::sync();
    activities::sync();
    playing::sync();
    status
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            let [lists, profiles] = activities::settings();
            host::define(vec![
                presets::settings(),
                games::settings(),
                lists,
                profiles,
                playing::settings(),
            ]);
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn setting_pressed(key: String) {
            if key == presets::LIST && is_on(Toggle::StatusPresets) {
                games::close();
                presets::open();
            } else if key == games::LIST && is_on(Toggle::IgnoreActivities) {
                presets::close();
                games::open();
            }
        }

        async fn gateway_event(tag: Hook, event: &Payload) {
            if tag == Hook::Sessions {
                games::running(event);
            } else {
                activities::event(tag, event);
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            if tag == Hook::GameWindow || matches!(event, UiEvent::Toggled(_)) {
                games::event(tag, event);
            } else {
                presets::event(tag, event).await;
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            activities::render(tag, id)
        }

        async fn deferred(tag: Hook, _id: u64) {
            if tag == Hook::Apps {
                activities::ask().await;
            }
        }

        async fn menu_action(tag: Hook, child: Option<u32>, _target: MenuTarget, _id: u64) {
            if tag == Hook::Presets {
                presets::pressed(child).await;
            }
        }
    }
}
