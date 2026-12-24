use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let (tweak, missing) = match toggle {
        Toggle::BetterUploadButton => (
            "upload-on-click",
            "the plus beside the message box was not found in this Discord version",
        ),
    };
    take(tweak).map_err(|err| Unavailable(format!("{missing} ({})", err.name())))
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

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }
    }
}
