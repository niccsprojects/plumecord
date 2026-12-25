use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::{Choice, Kind, Select, Spec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const THEMES: &str = include_str!("../../../crates/plumecord-themes/src/code/themes.tsv");
const THEME: &str = "codeTheme";
const OPACITY: &str = "codeOpacity";
const ICONS: &str = "codeIcons";
const ICON_CHOICES: [(&str, &str); 3] = [
    ("none", "None"),
    ("plain", "In the color of the text"),
    ("colored", "In their own colors"),
];
const PLAIN_ICONS: usize = 1;
const TIMES: [(&str, &str, &str, &str); 8] = [
    (
        "cozyFormat",
        "Next to the name",
        "[calendar] writes one of the four formats at the end. Empty keeps Discord's time",
        "[calendar]",
    ),
    (
        "compactFormat",
        "In compact mode",
        "Also shows when you point at a message without a name",
        "LT",
    ),
    (
        "tooltipFormat",
        "When you point at a time",
        "[relative] writes how long ago it was",
        "LLLL • [relative]",
    ),
    (
        "ariaLabelFormat",
        "For screen readers",
        "What a screen reader says",
        "[calendar]",
    ),
    (
        "sameDayFormat",
        "[calendar] today",
        "Text in [brackets] stays as it is",
        "[Today at] HH:mm:ss",
    ),
    (
        "lastDayFormat",
        "[calendar] yesterday",
        "HH counts to 24, hh to 12 with A for AM or PM",
        "[Yesterday at] HH:mm:ss",
    ),
    (
        "lastWeekFormat",
        "[calendar] in the last week",
        "ddd is the short day, dddd the long one",
        "ddd DD.MM.YYYY HH:mm:ss",
    ),
    (
        "sameElseFormat",
        "[calendar] before that",
        "MM is the month as a number, MMMM its name",
        "ddd DD.MM.YYYY HH:mm:ss",
    ),
];

struct Look {
    theme: usize,
    opacity: u8,
    icons: usize,
}

type Held = RefCell<(String, Switch)>;

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn themes() -> impl Iterator<Item = (&'static str, &'static str)> {
    THEMES.lines().filter_map(|line| {
        let mut cells = line.split('\t');
        Some((cells.next()?, cells.next()?))
    })
}

fn picked(key: &str, ids: &[&str], default: usize) -> usize {
    let Value::Text(picked) = setting(key) else {
        return default;
    };
    ids.iter().position(|id| *id == picked).unwrap_or(default)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a percentage first"
)]
fn look() -> Look {
    let ids = themes().map(|(id, _)| id).collect::<Vec<_>>();
    let opacity = match setting(OPACITY) {
        Value::Number(percent) if percent.is_finite() => percent.clamp(0.0, 100.0).round() as u8,
        _ => 100,
    };
    Look {
        theme: picked(THEME, &ids, 0),
        opacity,
        icons: picked(ICONS, &ICON_CHOICES.map(|(id, _)| id), PLAIN_ICONS),
    }
}

fn select(choices: impl Iterator<Item = (&'static str, &'static str)>, default: usize) -> Kind {
    let options = choices
        .map(|(value, label)| Choice {
            value: value.to_owned(),
            label: label.to_owned(),
        })
        .collect::<Vec<_>>();
    Kind::Select(Select {
        default: options[default].value.clone(),
        options,
    })
}

fn times() -> String {
    TIMES
        .map(|(key, ..)| match setting(key) {
            Value::Text(format) => format.replace(['\n', '\r'], " "),
            _ => String::new(),
        })
        .join("\n")
}

fn settings() -> Vec<Spec> {
    let mut specs = vec![
        Spec {
            key: THEME.to_owned(),
            title: "Theme".to_owned(),
            description: None,
            kind: select(themes(), 0),
        },
        Spec {
            key: ICONS.to_owned(),
            title: "Language icons".to_owned(),
            description: None,
            kind: select(ICON_CHOICES.into_iter(), PLAIN_ICONS),
        },
        Spec {
            key: OPACITY.to_owned(),
            title: "Background".to_owned(),
            description: Some("How much of the theme's background shows, 0 to 100".to_owned()),
            kind: Kind::Number(100.0),
        },
    ];
    specs.extend(TIMES.map(|(key, title, description, default)| Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Text(default.to_owned()),
    }));
    specs
}

fn name(toggle: Toggle) -> String {
    match toggle {
        Toggle::ShikiCodeblocks => {
            let Look {
                theme,
                opacity,
                icons,
            } = look();
            format!("code-theme-{theme}-{opacity}-{icons}")
        }
        Toggle::CustomTimestamps => format!("message-times-{}", times()),
        Toggle::DontRoundMyTimestamps => "whole-relative-times".to_owned(),
        Toggle::FixCodeblockGap => "no-code-block-gap".to_owned(),
    }
}

const fn missing(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::ShikiCodeblocks => {
            "code blocks were not found in this Discord version, so they stay as they are"
        }
        Toggle::CustomTimestamps => {
            "the times of messages were not found in this Discord version, so they stay as they are"
        }
        Toggle::DontRoundMyTimestamps => {
            "relative times were not found in this Discord version, so they stay rounded"
        }
        Toggle::FixCodeblockGap => {
            "code blocks were not found in this Discord version, so the gap stays"
        }
    }
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let name = name(toggle);
    take(&name)
        .map(|switch| RefCell::new((name, switch)))
        .map_err(|_| missing(toggle).into())
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let status = switchboard.sync(host::wanted, enable);
        for toggle in [Toggle::ShikiCodeblocks, Toggle::CustomTimestamps] {
            let Some(held) = switchboard.held(toggle) else {
                continue;
            };
            let name = name(toggle);
            if held.borrow().0 != name
                && let Ok(switch) = take(&name)
            {
                held.replace((name, switch));
            }
        }
        status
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
            host::report(&sync());
        }
    }
}
