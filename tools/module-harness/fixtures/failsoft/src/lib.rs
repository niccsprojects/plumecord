use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held, take};
use sunbird_sdk::Tweak;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let tweak = match toggle {
        Toggle::Good => Tweak::NoF1.name(),
        Toggle::Missing => "plumecord-test-missing",
    };
    take(tweak).map_err(|err| err.name().into())
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

struct Failsoft;

module! {
    impl Plugin for Failsoft {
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
