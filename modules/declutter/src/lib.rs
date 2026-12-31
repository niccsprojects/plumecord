use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, ToggleSet, Unavailable};
use sunbird::plugin::settings::{Spec, Value};
use sunbird::plugin::tweaks::{Held, hide, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);

const NO_ONBOARDING_DELAY: &str = "no-onboarding-delay";

struct Part {
    toggle: Toggle,
    key: &'static str,
    title: &'static str,
    about: &'static str,
    hold: fn() -> Option<Held>,
    missing: &'static str,
}

const NO_BUTTONS: &str =
    "The buttons were not found in this Discord version, so they stay by the message box";

const PARTS: [Part; 6] = [
    Part {
        toggle: Toggle::BetterSettings,
        key: "disableFade",
        title: "No fade",
        about: "Settings are there and gone at once",
        hold: || take("no-layer-fade").ok(),
        missing: "The fade was not found in this Discord version, so settings keep fading",
    },
    Part {
        toggle: Toggle::BetterSettings,
        key: "organizeMenu",
        title: "Sorted gear menu",
        about: "Each titled section of the gear's menu opens as a submenu",
        hold: || take("organize-settings-menu").ok(),
        missing: "The gear's menu was not found in this Discord version, so it stays one long list",
    },
    Part {
        toggle: Toggle::HideComposerButtons,
        key: "gift",
        title: "Hide the Gift button",
        about: "The one for Nitro and other gifts",
        hold: || hide("composer.gift").ok(),
        missing: NO_BUTTONS,
    },
    Part {
        toggle: Toggle::HideComposerButtons,
        key: "gif",
        title: "Hide the GIF button",
        about: "GIFs stay a tab in the emoji window",
        hold: || hide("composer.gif").ok(),
        missing: NO_BUTTONS,
    },
    Part {
        toggle: Toggle::HideComposerButtons,
        key: "stickers",
        title: "Hide the sticker button",
        about: "Stickers stay a tab in the emoji window",
        hold: || hide("composer.stickers").ok(),
        missing: NO_BUTTONS,
    },
    Part {
        toggle: Toggle::HideComposerButtons,
        key: "apps",
        title: "Hide the Apps button",
        about: "Apps stay in the menu of the plus button",
        hold: || hide("composer.apps").ok(),
        missing: NO_BUTTONS,
    },
];

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Option<Held>>> = RefCell::new(Switchboard::new());
    static HELD: RefCell<[Option<Held>; PARTS.len()]> = RefCell::default();
}

fn settings() -> Vec<Spec> {
    PARTS
        .iter()
        .map(|part| fields::switch(part.key, part.title, part.about, true))
        .collect()
}

fn enable(toggle: Toggle) -> Result<Option<Held>, Unavailable> {
    match toggle {
        Toggle::NoOnboardingDelay => take(NO_ONBOARDING_DELAY).map(Some).map_err(|_| {
            "The wait was not found in this Discord version, so it stays at 3 seconds".into()
        }),
        Toggle::BetterSettings | Toggle::HideComposerButtons => Ok(None),
    }
}

fn sync_parts() -> Vec<(Toggle, &'static str)> {
    HELD.with_borrow_mut(|held| {
        let mut missing: Vec<(Toggle, &'static str)> = Vec::new();
        for (slot, part) in held.iter_mut().zip(&PARTS) {
            if !host::wanted(part.toggle) || !fields::is_on(part.key) {
                *slot = None;
            } else if slot.is_none() {
                *slot = (part.hold)();
                let lost = (part.toggle, part.missing);
                if slot.is_none() && !missing.contains(&lost) {
                    missing.push(lost);
                }
            }
        }
        missing
    })
}

fn sync() -> Status {
    let mut status =
        SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    let missing = sync_parts();
    for toggle in [Toggle::BetterSettings, Toggle::HideComposerButtons] {
        let lost: Vec<&str> = missing
            .iter()
            .filter(|(from, _)| *from == toggle)
            .map(|(_, text)| *text)
            .collect();
        if !lost.is_empty() {
            status.unavailable.push((toggle.id(), lost.join(". ")));
        }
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
