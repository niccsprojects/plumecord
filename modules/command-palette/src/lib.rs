use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const KEEP_CHANNEL: &str = "keep-channel";

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Switch>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Switch, Unavailable> {
    match toggle {
        Toggle::KeepCurrentChannel => take(KEEP_CHANNEL).map_err(|_| {
            "The open channel was not found in this Discord version, so it starts on Friends".into()
        }),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

struct Module;

module! {
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(Vec::new());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }
    }
}
