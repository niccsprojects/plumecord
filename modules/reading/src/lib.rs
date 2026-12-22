use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::settings::{Choice, Kind, Select, Spec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const THEME: &str = "codeTheme";
const THEMES: [(&str, &str); 8] = [
    ("vscode", "VS Code"),
    ("github", "GitHub"),
    ("one", "One"),
    ("dracula", "Dracula"),
    ("monokai", "Monokai"),
    ("nord", "Nord"),
    ("solarized", "Solarized"),
    ("catppuccin", "Catppuccin"),
];

struct Held {
    theme: Option<usize>,
    _switch: Switch,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn theme() -> usize {
    let Value::Text(picked) = setting(THEME) else {
        return 0;
    };
    THEMES
        .iter()
        .position(|(id, _)| *id == picked)
        .unwrap_or_default()
}

fn theme_setting() -> Spec {
    Spec {
        key: THEME.to_owned(),
        title: "Code theme".to_owned(),
        description: Some(
            "Dracula, Monokai and Nord are dark only, in light mode Discord's colors stay"
                .to_owned(),
        ),
        kind: Kind::Select(Select {
            options: THEMES
                .iter()
                .map(|&(id, name)| Choice {
                    value: id.to_owned(),
                    label: name.to_owned(),
                })
                .collect(),
            default: THEMES[0].0.to_owned(),
        }),
    }
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let picked = theme();
    let (theme, name, missing) = match toggle {
        Toggle::ShikiCodeblocks => (
            Some(picked),
            format!("code-theme-{picked}"),
            "Discord's colors were not found in this Discord build, so code keeps them",
        ),
        Toggle::DontRoundMyTimestamps => (
            None,
            "whole-relative-times".to_owned(),
            "relative times were not found in this Discord build, so they stay rounded",
        ),
        Toggle::FixCodeblockGap => (
            None,
            "no-code-block-gap".to_owned(),
            "code blocks were not found in this Discord build, so the gap stays",
        ),
    };
    take(&name)
        .map(|switch| Held {
            theme,
            _switch: switch,
        })
        .map_err(|_| missing.into())
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let code = Toggle::ShikiCodeblocks;
        let picked = theme();
        if switchboard
            .held(code)
            .is_some_and(|held| held.theme != Some(picked))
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
            host::define(vec![theme_setting()]);
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }
    }
}
