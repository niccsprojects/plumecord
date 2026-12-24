use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting, request_restart};
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const ONLY_SNOW: &str = "onlySnow";

struct Held {
    only_snow: bool,
    _switch: Switch,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn only_snow() -> bool {
    matches!(setting(ONLY_SNOW), Value::Switch(true))
}

fn settings() -> Vec<Spec> {
    vec![Spec {
        key: ONLY_SNOW.to_owned(),
        title: "Only Snow Halation".to_owned(),
        description: Some("Never the beat".to_owned()),
        kind: Kind::Switch(SwitchSpec {
            default: false,
            holds: None,
        }),
    }]
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::SecretRingToneEnabler => {
            let only_snow = only_snow();
            let tweak = if only_snow {
                "secret-ringtone-snow"
            } else {
                "secret-ringtone"
            };
            take(tweak)
                .map(|switch| Held {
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
    }
}

fn held() -> Option<bool> {
    SWITCHBOARD.with_borrow(|switchboard| {
        switchboard
            .held(Toggle::SecretRingToneEnabler)
            .map(|held| held.only_snow)
    })
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let ringtone = Toggle::SecretRingToneEnabler;
        if switchboard
            .held(ringtone)
            .is_some_and(|held| held.only_snow != only_snow())
        {
            switchboard.sync(|toggle| toggle != ringtone && host::wanted(toggle), enable);
        }
        switchboard.sync(host::wanted, enable)
    })
}

struct Module;

module! {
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

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }
    }
}
