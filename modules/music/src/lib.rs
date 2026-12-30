use std::cell::{Cell, RefCell};

use plumecord_sdk::{Status, Switchboard, ToggleSet, Unavailable};
use sunbird::plugin::settings::{Spec, Value};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::ui::toast;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);

const BROWSERS: &str = "browsers";
const HOVER_BUTTONS: &str = "hoverButtons";
const HIDES: &str = "hideWhenPaused";
const SUNG: &str = "sungLine";
const CLEAR: &str = "clearLyrics";
const CLEARS: &str = "lyrics-clear";
const FAILED: &str = "noPlayers";
const NO_PLACE: &str = "the place above your name was not found in this Discord version";
const NO_PLAYERS: &str = "this version of Windows doesn't say which song is playing";

type Held = RefCell<(String, Switch)>;

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static NO_MEDIA: Cell<bool> = const { Cell::new(false) };
}

fn settings() -> Vec<Spec> {
    vec![
        fields::switch(
            BROWSERS,
            "Show browsers too",
            "Songs and videos from your browser",
            true,
        ),
        fields::switch(
            HOVER_BUTTONS,
            "Buttons only on hover",
            "They show while you point at the panel",
            false,
        ),
        fields::switch(
            HIDES,
            "Hide when paused",
            "After five minutes paused, until it plays again",
            true,
        ),
        fields::switch(
            SUNG,
            "Show the sung line in the panel",
            "Looks up every song you play, even while the lyrics are closed",
            false,
        ),
        fields::button(
            CLEAR,
            "Clear saved lyrics",
            "The words of the last 200 songs on this PC",
        ),
    ]
}

fn name(toggle: Toggle) -> String {
    if toggle == Toggle::Lyrics {
        return format!("lyrics-{}", u8::from(fields::is_on(SUNG)));
    }
    let [browsers, hover, hides] =
        [BROWSERS, HOVER_BUTTONS, HIDES].map(|key| u8::from(fields::is_on(key)));
    format!("music-{browsers}-{hover}-{hides}")
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::MusicPanel | Toggle::Lyrics => {
            if toggle == Toggle::MusicPanel {
                NO_MEDIA.set(false);
            }
            let name = name(toggle);
            take(&name)
                .map(|switch| RefCell::new((name, switch)))
                .map_err(|_| NO_PLACE.into())
        }
    }
}

fn sync() -> Status {
    let mut status = SWITCHBOARD.with_borrow_mut(|switchboard| {
        let status = switchboard.sync(host::wanted, enable);
        for toggle in [Toggle::MusicPanel, Toggle::Lyrics] {
            if let Some(held) = switchboard.held(toggle) {
                let name = name(toggle);
                if held.borrow().0 != name
                    && let Ok(switch) = take(&name)
                {
                    held.replace((name, switch));
                }
            }
        }
        status
    });
    if NO_MEDIA.get() && host::wanted(Toggle::MusicPanel) {
        status
            .unavailable
            .push((Toggle::MusicPanel.id(), NO_PLAYERS.to_owned()));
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

        async fn setting_pressed(key: String) {
            if key == FAILED {
                NO_MEDIA.set(true);
                host::report(&sync());
            } else if key == CLEAR {
                let cleared = take(CLEARS).is_ok();
                toast(if cleared {
                    "Lyrics cleared"
                } else {
                    "Couldn't clear the lyrics"
                });
            }
        }
    }
}
