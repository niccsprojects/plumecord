use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const NO_ONBOARDING_DELAY: &str = "no-onboarding-delay";

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Switch>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Switch, Unavailable> {
    match toggle {
        Toggle::NoOnboardingDelay => take(NO_ONBOARDING_DELAY).map_err(|_| {
            "The wait was not found in this Discord version, so it stays at 3 seconds".into()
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
