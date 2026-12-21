use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const OPEN_ACCOUNT_BADGE: &str = "open-account-badge";

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::OpenAccountBadge => take(OPEN_ACCOUNT_BADGE).map_err(|err| {
            Unavailable(format!(
                "this Discord build keeps counting every account on the taskbar badge ({})",
                err.name()
            ))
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
