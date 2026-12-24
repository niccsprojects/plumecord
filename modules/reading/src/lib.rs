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

#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    theme: usize,
    opacity: u8,
    icons: usize,
}

struct Held {
    look: Option<Look>,
    _switch: Switch,
}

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

fn settings() -> Vec<Spec> {
    vec![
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
    ]
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let look = look();
    let (look, name, missing) = match toggle {
        Toggle::ShikiCodeblocks => (
            Some(look),
            format!("code-theme-{}-{}-{}", look.theme, look.opacity, look.icons),
            "code blocks were not found in this Discord version, so they stay as they are",
        ),
        Toggle::DontRoundMyTimestamps => (
            None,
            "whole-relative-times".to_owned(),
            "relative times were not found in this Discord version, so they stay rounded",
        ),
        Toggle::FixCodeblockGap => (
            None,
            "no-code-block-gap".to_owned(),
            "code blocks were not found in this Discord version, so the gap stays",
        ),
    };
    take(&name)
        .map(|switch| Held {
            look,
            _switch: switch,
        })
        .map_err(|_| missing.into())
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let code = Toggle::ShikiCodeblocks;
        let look = look();
        if switchboard
            .held(code)
            .is_some_and(|held| held.look != Some(look))
        {
            switchboard.sync(|toggle| toggle != code && host::wanted(toggle), enable);
        }
        switchboard.sync(host::wanted, enable)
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
