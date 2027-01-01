use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::{Kind, Spec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);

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
const WORDS: &str = "coveredWords";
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

fn times() -> String {
    TIMES
        .map(|(key, ..)| fields::text_of(key).replace(['\n', '\r'], " "))
        .join("\n")
}

fn settings() -> Vec<Spec> {
    let mut specs = vec![
        fields::select(THEME, "Theme", "", &themes().collect::<Vec<_>>()),
        fields::select_from(
            ICONS,
            "Language icons",
            "",
            &ICON_CHOICES,
            ICON_CHOICES[PLAIN_ICONS].0,
        ),
        fields::number(
            OPACITY,
            "Background",
            "How much of the theme's background shows, 0 to 100",
            100.0,
        ),
    ];
    specs.push(Spec {
        key: WORDS.to_owned(),
        title: "Words to cover".to_owned(),
        description: Some("One word or phrase per line. spider* covers spiders too".to_owned()),
        kind: Kind::Multiline(String::new()),
    });
    specs.extend(
        TIMES.map(|(key, title, description, default)| {
            fields::text(key, title, description, default)
        }),
    );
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
        Toggle::MarkdownTables => "message-tables".to_owned(),
        Toggle::MessageColors => "color-codes".to_owned(),
        Toggle::ToneIndicators => "tone-tips".to_owned(),
        Toggle::RevealAllSpoilers => "reveal-all-spoilers".to_owned(),
        Toggle::ContentWarning => format!("cover-words-{}", fields::text_of(WORDS)),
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
        Toggle::MarkdownTables => {
            "tables were not found in this Discord version, so they stay as text"
        }
        Toggle::MessageColors => {
            "the text of messages was not found in this Discord version, so color codes stay plain"
        }
        Toggle::ToneIndicators => {
            "the text of messages was not found in this Discord version, so tags get no tooltip"
        }
        Toggle::RevealAllSpoilers => {
            "spoilers were not found in this Discord version, so they open one by one"
        }
        Toggle::ContentWarning => {
            "the text of messages was not found in this Discord version, so no words get covered"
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
        for toggle in [
            Toggle::ShikiCodeblocks,
            Toggle::CustomTimestamps,
            Toggle::ContentWarning,
        ] {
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
