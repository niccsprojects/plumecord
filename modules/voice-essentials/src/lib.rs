mod call_log;
mod call_window;

use std::cell::{Cell, RefCell};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, ToggleSet as _, Unavailable, quoted};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::json::Value as Json;
use sunbird::plugin::log::Level;
use sunbird::plugin::settings::{Field, FieldKind, Slider, Spec, Value};
use sunbird::plugin::storage;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::MenuTarget;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::relationships!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);
plumecord_sdk::times!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Voice,
    Ready,
    People,
    OpenLog,
    LogWindow,
    LogPart,
}

#[expect(
    dead_code,
    reason = "each hook is held for as long as its toggle is on"
)]
enum Held {
    Tweak(Switch),
    Log(call_log::Hooks),
}

const VOICES: &str = "plumecord:narrator/voices";
const OPTIONS: &str = "plumecord:narrator/options";
const TRY: &str = "plumecord:narrator/try";
const AUTOMATIC: &str = "auto";
const FULL: f64 = 100.0;

const TRY_IT: &str = "narratorTry";
const VOICE: &str = "narratorVoice";
const VOLUME: &str = "narratorVolume";
const SPEED: &str = "narratorSpeed";
const JOIN: &str = "narratorJoin";
const LEAVE: &str = "narratorLeave";
const MOVE: &str = "narratorMove";
const MANY: &str = "narratorMany";
const OWN: &str = "narratorOwn";
const MUTE: &str = "narratorMute";
const MUTED: &str = "narratorMuted";
const UNMUTED: &str = "narratorUnmuted";
const DEAFENED: &str = "narratorDeafened";
const UNDEAFENED: &str = "narratorUndeafened";
const QUIET: &str = "narratorQuiet";
const LATIN: &str = "narratorLatin";

const PROBLEMS: [(&str, Option<&str>); 3] = [
    ("narratorWorks", None),
    ("narratorNoVoice", Some("Windows has no voice that works")),
    ("narratorNoSound", Some("The voice couldn't be played")),
];

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static PROBLEM: Cell<Option<&'static str>> = const { Cell::new(None) };
}

fn voices(on: bool) -> Vec<(String, String)> {
    let mut voices = vec![(AUTOMATIC.to_owned(), "Automatic".to_owned())];
    if on && let Some(found) = storage::get(VOICES).and_then(|text| Json::parse(&text)) {
        voices.extend(found.items().iter().filter_map(|voice| {
            let mut parts = voice.items().into_iter();
            Some((parts.next()?.text()?, parts.next()?.text()?))
        }));
    }
    voices
}

fn slider(key: &str, title: &str, description: &str, [min, max]: [f64; 2]) -> Field {
    Field {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: FieldKind::Slider(Slider {
            default: FULL,
            min,
            max,
            step: 5.0,
        }),
    }
}

fn basic(spec: Spec) -> Field {
    Field {
        key: spec.key,
        title: spec.title,
        description: spec.description,
        kind: FieldKind::Basic(spec.kind),
    }
}

fn settings(on: bool) -> Vec<Field> {
    let voices = voices(on);
    let voices: Vec<(&str, &str)> = voices
        .iter()
        .map(|(id, name)| (id.as_str(), name.as_str()))
        .collect();
    let mut page = vec![
        basic(fields::button(
            TRY_IT,
            "Try it",
            "Says one line with your name",
        )),
        basic(fields::select_from(
            VOICE,
            "Voice",
            "Automatic takes one that fits Discord's language",
            &voices,
            AUTOMATIC,
        )),
        slider(
            VOLUME,
            "Volume",
            "Only this voice, not Discord or Windows",
            [0.0, 100.0],
        ),
        slider(SPEED, "Speed", "100 is normal", [50.0, 300.0]),
    ];
    let texts = [
        (
            JOIN,
            "When somebody joins",
            "{name} and {channel} are filled in. Empty says nothing",
            "{name} joined",
        ),
        (LEAVE, "When somebody leaves", "", "{name} left"),
        (
            MOVE,
            "When somebody moves away",
            "",
            "{name} moved to {channel}",
        ),
        (
            MANY,
            "When many come or go at once",
            "Stands in for the name",
            "{count} people",
        ),
    ];
    page.extend(
        texts.map(|(key, title, description, text)| {
            basic(fields::text(key, title, description, text))
        }),
    );
    page.extend([
        basic(fields::switch(
            OWN,
            "Your own joining and leaving",
            "Also when you change the channel",
            false,
        )),
        basic(fields::switch(
            MUTE,
            "Muting and deafening yourself",
            "Says the four words below",
            true,
        )),
        basic(fields::text(MUTED, "When you mute", "", "Muted")),
        basic(fields::text(UNMUTED, "When you unmute", "", "Unmuted")),
        basic(fields::text(DEAFENED, "When you deafen", "", "Deafened")),
        basic(fields::text(
            UNDEAFENED,
            "When you undeafen",
            "",
            "Undeafened",
        )),
        basic(fields::switch(
            QUIET,
            "Quiet while you're deafened",
            "Says nothing about others then",
            true,
        )),
        basic(fields::switch(
            LATIN,
            "Latin letters only",
            "Leaves other letters out of names",
            false,
        )),
    ]);
    page.extend(call_log::settings().into_iter().map(basic));
    page
}

fn options() -> String {
    let voice = fields::text_of(VOICE);
    let texts = [
        (
            "voice",
            if voice == AUTOMATIC {
                String::new()
            } else {
                voice
            },
        ),
        ("join", fields::text_of(JOIN)),
        ("leave", fields::text_of(LEAVE)),
        ("moved", fields::text_of(MOVE)),
        ("many", fields::text_of(MANY)),
        ("muted", fields::text_of(MUTED)),
        ("unmuted", fields::text_of(UNMUTED)),
        ("deafened", fields::text_of(DEAFENED)),
        ("undeafened", fields::text_of(UNDEAFENED)),
    ]
    .map(|(key, text)| format!("{}:{}", quoted(key), quoted(&text)));
    let switches = [
        ("own", OWN),
        ("mute", MUTE),
        ("quiet", QUIET),
        ("latin", LATIN),
    ]
    .map(|(key, setting)| format!("{}:{}", quoted(key), fields::is_on(setting)));
    let numbers = [("volume", VOLUME), ("speed", SPEED)].map(|(key, setting)| {
        let number = fields::number_of(setting).unwrap_or(FULL);
        format!("{}:{number}", quoted(key))
    });
    format!(
        "{{{},{},{}}}",
        texts.join(","),
        switches.join(","),
        numbers.join(",")
    )
}

fn tell(key: &str, json: &str) {
    if storage::set(key, json).is_err() {
        host::say_once(Level::Warn, "the voice doesn't take its settings");
    }
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::NoiseMenu => take("noise-menu").map(Held::Tweak).map_err(|_| {
            Unavailable("the microphone menu isn't found in this Discord version".to_owned())
        }),
        Toggle::MutedServersActivityBadge => take("muted-badge").map(Held::Tweak).map_err(|_| {
            Unavailable("the voice badge isn't found in this Discord version".to_owned())
        }),
        Toggle::VoiceChannelLog => call_log::hooks().map(Held::Log),
        Toggle::VcNarrator => {
            tell(OPTIONS, &options());
            take("narrator")
                .map(Held::Tweak)
                .map_err(|err| Unavailable(format!("the voice can't start ({})", err.name())))
        }
    }
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn sync() -> Status {
    let before = is_on(Toggle::VcNarrator);
    let mut status =
        SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    let on = is_on(Toggle::VcNarrator);
    if on != before {
        PROBLEM.set(None);
        host::define_page(settings(on));
        if on {
            tell(OPTIONS, &options());
        }
    }
    if on && let Some(problem) = PROBLEM.get() {
        status
            .unavailable
            .push((Toggle::VcNarrator.id(), problem.to_owned()));
    }
    status
}

async fn know_people() {
    if is_on(Toggle::VoiceChannelLog) {
        call_log::know_people().await;
    }
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define_page(settings(false));
            host::report(&sync());
            know_people().await;
            Ok(())
        }

        async fn setting_changed(key: String, _value: Value) {
            if Toggle::ALL.iter().any(|toggle| toggle.id() == key) {
                host::report(&sync());
                know_people().await;
            } else if [call_log::BUTTON, call_log::FRIENDS].contains(&key.as_str()) {
                if is_on(Toggle::VoiceChannelLog) {
                    call_log::adopt();
                }
            } else if is_on(Toggle::VcNarrator) {
                tell(OPTIONS, &options());
            }
        }

        async fn account_switched(_user: u64) {
            if is_on(Toggle::VoiceChannelLog) {
                call_log::forget();
                call_log::start();
            }
            know_people().await;
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            if tag == Hook::People {
                call_log::person(payload).await;
            } else {
                call_log::event(tag, payload).await;
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, event) {
                (Hook::OpenLog, UiEvent::Press) => call_window::open().await,
                (Hook::LogWindow, UiEvent::Dismissed) => call_window::close(),
                _ => {}
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, _id: u64) {
            if tag == Hook::OpenLog {
                call_window::open().await;
            }
        }

        fn menu_action_visible(_tag: Hook, _target: MenuTarget, id: u64) -> bool {
            call_log::in_channel(id)
        }

        async fn setting_pressed(key: String) {
            if key == TRY_IT {
                if is_on(Toggle::VcNarrator) {
                    tell(TRY, "true");
                }
            } else if let Some((_, problem)) = PROBLEMS.iter().find(|(name, _)| *name == key) {
                PROBLEM.set(*problem);
                host::report(&sync());
            }
        }
    }
}
