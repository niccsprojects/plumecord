use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, ToggleSet, Unavailable};
use sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get};
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const NO_ONBOARDING_DELAY: &str = "no-onboarding-delay";

struct Part {
    key: &'static str,
    title: &'static str,
    about: &'static str,
    switch: &'static str,
    missing: &'static str,
}

const BETTER_SETTINGS: [Part; 2] = [
    Part {
        key: "disableFade",
        title: "No fade",
        about: "Settings are there and gone at once",
        switch: "no-layer-fade",
        missing: "The fade was not found in this Discord version, so settings keep fading",
    },
    Part {
        key: "organizeMenu",
        title: "Sorted gear menu",
        about: "Each titled section of the gear's menu opens as a submenu",
        switch: "organize-settings-menu",
        missing: "The gear's menu was not found in this Discord version, so it stays one long list",
    },
];

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Option<Switch>>> = RefCell::new(Switchboard::new());
    static PARTS: RefCell<[Option<Switch>; 2]> = const { RefCell::new([None, None]) };
}

fn settings() -> Vec<Spec> {
    BETTER_SETTINGS
        .iter()
        .map(|part| Spec {
            key: part.key.to_owned(),
            title: part.title.to_owned(),
            description: Some(part.about.to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: true,
                holds: None,
            }),
        })
        .collect()
}

fn enable(toggle: Toggle) -> Result<Option<Switch>, Unavailable> {
    match toggle {
        Toggle::NoOnboardingDelay => take(NO_ONBOARDING_DELAY).map(Some).map_err(|_| {
            "The wait was not found in this Discord version, so it stays at 3 seconds".into()
        }),
        Toggle::BetterSettings => Ok(None),
    }
}

fn sync_parts(on: bool) -> Vec<&'static str> {
    PARTS.with_borrow_mut(|held| {
        let mut missing = Vec::new();
        for (slot, part) in held.iter_mut().zip(&BETTER_SETTINGS) {
            if !on || !matches!(get(part.key), Value::Switch(true)) {
                *slot = None;
            } else if slot.is_none() {
                *slot = take(part.switch).ok();
                if slot.is_none() {
                    missing.push(part.missing);
                }
            }
        }
        missing
    })
}

fn sync() -> Status {
    let mut status =
        SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    let missing = sync_parts(host::wanted(Toggle::BetterSettings));
    if !missing.is_empty() {
        status
            .unavailable
            .push((Toggle::BetterSettings.id(), missing.join(". ")));
    }
    status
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
            host::report(&sync());
        }
    }
}
