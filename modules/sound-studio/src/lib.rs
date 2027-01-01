mod editor;
mod names;
mod sounds;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::{Spec, Value, request_restart};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::tags! {
    enum Hook {
        Window,
        Editor,
        Search,
        Back,
        Source,
        File,
        Volume,
        Remove,
        Listen,
        ..Sound
    }
}

const ONLY_SNOW: &str = "onlySnow";
const CHOOSE: &str = "chooseSounds";

enum Held {
    Ringtone { only_snow: bool, _switch: Switch },
    Sounds { _sounds: sounds::Sounds },
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn settings() -> Vec<Spec> {
    vec![
        fields::switch(
            ONLY_SNOW,
            "Only Snow Halation",
            "Never the other secret ringtone",
            false,
        ),
        fields::button(
            CHOOSE,
            "Choose sounds",
            "Pick a file for a sound, make it quieter or turn it off",
        ),
    ]
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::SecretRingToneEnabler => {
            let only_snow = fields::is_on(ONLY_SNOW);
            let tweak = if only_snow {
                "secret-ringtone-snow"
            } else {
                "secret-ringtone"
            };
            take(tweak)
                .map(|switch| Held::Ringtone {
                    only_snow,
                    _switch: switch,
                })
                .map_err(|err| {
                    Unavailable(format!(
                        "the ringtone was not found in this Discord version ({})",
                        err.name()
                    ))
                })
        }
        Toggle::CustomSounds => sounds::start().map(|sounds| Held::Sounds { _sounds: sounds }),
    }
}

fn snow(switchboard: &Switchboard<Toggle, Held>) -> Option<bool> {
    match switchboard.held(Toggle::SecretRingToneEnabler) {
        Some(Held::Ringtone { only_snow, .. }) => Some(*only_snow),
        _ => None,
    }
}

fn held() -> Option<bool> {
    SWITCHBOARD.with_borrow(snow)
}

fn on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn sync() -> Status {
    if !host::wanted(Toggle::CustomSounds) {
        editor::close();
    }
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let ringtone = Toggle::SecretRingToneEnabler;
        if snow(switchboard).is_some_and(|only_snow| only_snow != fields::is_on(ONLY_SNOW)) {
            switchboard.sync(|toggle| toggle != ringtone && host::wanted(toggle), enable);
        }
        switchboard.sync(host::wanted, enable)
    })
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(settings());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            let before = held();
            host::report(&sync());
            if held() != before {
                request_restart();
            }
        }

        async fn setting_pressed(key: String) {
            if key == CHOOSE && on(Toggle::CustomSounds) {
                editor::open();
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            editor::event(tag, event).await;
        }
    }
}
