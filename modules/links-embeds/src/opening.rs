use std::cell::Cell;

use crate::rules::{APPS, CUSTOM, ENGINES, color_switches, engine_switch};
use crate::sunbird::plugin::settings::{
    Choice, Kind, Select, Spec, SwitchSpec, Value, get as setting,
};
use crate::sunbird::plugin::tweaks::take;
use crate::{Toggle, is_on};

const DOMAIN: &str = "domain";
const FILE: &str = "file";
const PROGRAMS_SWITCH: &str = "skip-file-warning";
const ENGINE: &str = "replacementEngine";
const ENGINE_ADDRESS: &str = "customEngineURL";
const PATTERNS: &str = "patterns";
const TITLES: [&str; APPS.len()] = [
    "Spotify",
    "Steam",
    "Epic Games",
    "Tidal",
    "Apple Music",
    "VRCX",
    "Telegram",
];
const NO_LINKS: &str =
    "what a pressed link does was not found in this Discord build, so links open as before";

thread_local! {
    static PROGRAMS: Cell<bool> = const { Cell::new(false) };
}

fn switch(key: &str, title: &str, description: &str, default: bool) -> Spec {
    Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind: Kind::Switch(SwitchSpec {
            default,
            holds: None,
        }),
    }
}

pub fn settings() -> Vec<Spec> {
    let choice = |value: &str, label: &str| Choice {
        value: value.to_owned(),
        label: label.to_owned(),
    };
    let mut specs = APPS
        .iter()
        .zip(TITLES)
        .map(|(app, title)| {
            switch(
                app,
                title,
                &format!("Open links to {title} in its app"),
                false,
            )
        })
        .collect::<Vec<_>>();
    specs.push(switch(
        DOMAIN,
        "Websites",
        "Any website opens at once, links to programs still ask",
        true,
    ));
    let programs = take(PROGRAMS_SWITCH).is_ok();
    PROGRAMS.set(programs);
    specs.push(switch(
        FILE,
        "Programs too",
        if programs {
            "Files that can harm your PC download at once. Needs Websites"
        } else {
            "Not available on this Discord build, programs always ask"
        },
        false,
    ));
    specs.push(Spec {
        key: ENGINE.to_owned(),
        title: "Search engine".to_owned(),
        description: Some("What selected text is searched with".to_owned()),
        kind: Kind::Select(Select {
            options: ENGINES
                .iter()
                .map(|engine| choice(engine, engine))
                .chain([choice(CUSTOM, "My own address")])
                .collect(),
            default: ENGINES[0].to_owned(),
        }),
    });
    specs.push(Spec {
        key: ENGINE_ADDRESS.to_owned(),
        title: "My own address".to_owned(),
        description: Some("Starts with https, the text goes at its end or at %s".to_owned()),
        kind: Kind::Text(String::new()),
    });
    specs.push(Spec {
        key: PATTERNS.to_owned(),
        title: "Patterns".to_owned(),
        description: Some("One per line, like *.example.com #eb7396".to_owned()),
        kind: Kind::Multiline(String::new()),
    });
    specs
}

fn is_set(key: &str) -> bool {
    matches!(setting(key), Value::Switch(true))
}

fn text(key: &str) -> String {
    match setting(key) {
        Value::Text(text) => text,
        _ => String::new(),
    }
}

pub fn enable(toggle: Toggle) -> Result<(), &'static str> {
    let (switch, missing) = match toggle {
        Toggle::OpenInApp => ("open-in-app-spotify", NO_LINKS),
        Toggle::AlwaysTrust => ("skip-link-warning", NO_LINKS),
        Toggle::ReplaceGoogleSearch => (
            "search-engine-duckduckgo",
            "Search with Google was not found in this Discord build, so it stays",
        ),
        Toggle::ReplyTimestamp => (
            "reply-timestamps",
            "the line above a reply was not found in this Discord build, so it shows no time",
        ),
        Toggle::UrlHighlighter => (
            "link-color-ffffff-example.com",
            "links in messages were not found in this Discord build, so they keep their color",
        ),
        _ => return Ok(()),
    };
    take(switch).map(drop).map_err(|_| missing)
}

pub fn wanted() -> Vec<String> {
    let mut wanted = Vec::new();
    if is_on(Toggle::OpenInApp) {
        wanted.extend(
            APPS.iter()
                .filter(|app| is_set(app))
                .map(|app| format!("open-in-app-{app}")),
        );
    }
    if is_on(Toggle::AlwaysTrust) && !matches!(setting(DOMAIN), Value::Switch(false)) {
        wanted.push("skip-link-warning".to_owned());
        if PROGRAMS.get() && is_set(FILE) {
            wanted.push(PROGRAMS_SWITCH.to_owned());
        }
    }
    if is_on(Toggle::ReplaceGoogleSearch) {
        let engine = Some(text(ENGINE)).filter(|engine| !engine.is_empty());
        let engine = engine.as_deref().unwrap_or(ENGINES[0]);
        wanted.extend(engine_switch(engine, &text(ENGINE_ADDRESS)));
    }
    if is_on(Toggle::ReplyTimestamp) {
        wanted.push("reply-timestamps".to_owned());
    }
    if is_on(Toggle::UrlHighlighter) {
        wanted.extend(color_switches(&text(PATTERNS)));
    }
    wanted
}
