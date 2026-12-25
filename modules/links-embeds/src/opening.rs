use std::cell::{Cell, RefCell};

use crate::rules::{APPS, CUSTOM, ENGINES, color_switches, engine_id};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{
    Choice, Kind, Select, Spec, SwitchSpec, Value, get as setting,
};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Choice as Row, MessageAction, add_message_action, open_url,
};
use crate::{Hook, Toggle, is_on};

const DOMAIN: &str = "domain";
const FILE: &str = "file";
const PROGRAMS_SWITCH: &str = "skip-file-warning";
const ENGINE: &str = "replacementEngine";
const ENGINE_ADDRESS: &str = "customEngineURL";
const ENGINE_NAME: &str = "customEngineName";
const OFF: &str = "off";
const PATTERNS: &str = "patterns";
const BOLD: &str = "boldUrls";
const EVERYWHERE: &str = "highlightEmbeds";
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
    "what a pressed link does was not found in this Discord version, so links open as before";

thread_local! {
    static PROGRAMS: Cell<bool> = const { Cell::new(false) };
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

struct Menu {
    _row: Action,
    _place: Switch,
    engines: Vec<Engine>,
}

#[derive(Clone, PartialEq, Eq)]
struct Engine {
    label: String,
    id: String,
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
        .map(|(app, title)| switch(app, title, &format!("Open {title} links in the app"), true))
        .collect::<Vec<_>>();
    specs.push(switch(
        DOMAIN,
        "Websites",
        "Any website opens without asking, programs and .zip files still ask",
        true,
    ));
    let programs = take(PROGRAMS_SWITCH).is_ok();
    PROGRAMS.set(programs);
    specs.push(switch(
        FILE,
        "Programs too",
        if programs {
            "Files that can harm your PC, .zip too, open at once. Needs Websites"
        } else {
            "Not available on this Discord version, programs always ask"
        },
        false,
    ));
    specs.push(Spec {
        key: ENGINE.to_owned(),
        title: "Search engine".to_owned(),
        description: Some("Used by Search Text in the right-click menu".to_owned()),
        kind: Kind::Select(Select {
            options: [
                choice(OFF, "Choose each time"),
                choice(CUSTOM, "My own engine"),
            ]
            .into_iter()
            .chain(ENGINES.iter().map(|engine| choice(engine, engine)))
            .collect(),
            default: OFF.to_owned(),
        }),
    });
    specs.push(Spec {
        key: ENGINE_NAME.to_owned(),
        title: "Name of my own engine".to_owned(),
        description: Some("When empty, the menu shows its website".to_owned()),
        kind: Kind::Text(String::new()),
    });
    specs.push(Spec {
        key: ENGINE_ADDRESS.to_owned(),
        title: "Address of my own engine".to_owned(),
        description: Some("Starts with https://. Your text goes to %s, or to the end".to_owned()),
        kind: Kind::Text(String::new()),
    });
    specs.push(Spec {
        key: PATTERNS.to_owned(),
        title: "Websites and colors".to_owned(),
        description: Some(
            "One per line, like *.example.com #ff5555. The first match counts".to_owned(),
        ),
        kind: Kind::Multiline(String::new()),
    });
    specs.push(switch(
        BOLD,
        "Bold links",
        "Links with a color are bold too",
        false,
    ));
    specs.push(switch(
        EVERYWHERE,
        "Embeds and named links",
        "Links in embeds and links behind other text get their color too",
        false,
    ));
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

fn one_engine() -> Option<String> {
    engine_id(&text(ENGINE), &text(ENGINE_ADDRESS), &text(ENGINE_NAME))
}

fn engines() -> Vec<Engine> {
    let known = ENGINES.iter().map(|engine| Engine {
        label: (*engine).to_owned(),
        id: engine.to_ascii_lowercase(),
    });
    let own = engine_id(CUSTOM, &text(ENGINE_ADDRESS), &text(ENGINE_NAME)).map(|id| {
        let name = text(ENGINE_NAME).trim().to_owned();
        let host = id.split('/').nth(2).unwrap_or_default().to_owned();
        Engine {
            label: if name.is_empty() { host } else { name },
            id,
        }
    });
    known.chain(own).collect()
}

fn menu(engines: Vec<Engine>) -> Result<Menu, String> {
    let row = |label: &str, icon: Option<&str>| Row {
        label: label.to_owned(),
        icon: icon.map(|icon| Icon::Mana(icon.to_owned())),
        danger: false,
    };
    let tag = u32::from(Hook::Search);
    let place = take(&format!("place-row-{tag}-instead-search-only"))
        .map_err(|err| err.name().to_owned())?;
    let action = MessageAction {
        row: row("Search Text", Some("MagnifyingGlass")),
        priority: 0,
        conditional: false,
        children: engines
            .iter()
            .map(|engine| row(&engine.label, None))
            .collect(),
    };
    Ok(Menu {
        _row: add_message_action(tag, &action).map_err(|err| err.name().to_owned())?,
        _place: place,
        engines,
    })
}

pub fn sync_menu() {
    let wanted = (is_on(Toggle::ReplaceGoogleSearch) && one_engine().is_none()).then(engines);
    let current = MENU.with_borrow(|menu| menu.as_ref().map(|menu| menu.engines.clone()));
    if wanted == current {
        return;
    }
    drop(MENU.take());
    let Some(engines) = wanted else {
        return;
    };
    match menu(engines) {
        Ok(menu) => MENU.set(Some(menu)),
        Err(err) => write(Level::Warn, &format!("search menu: not there ({err})")),
    }
}

pub fn search(child: Option<u32>, message: &Message) {
    let picked = MENU.with_borrow(|menu| {
        let at = usize::try_from(child?).ok()?;
        Some(menu.as_ref()?.engines.get(at)?.id.clone())
    });
    let (Some(id), Some(text)) = (picked, message.content()) else {
        return;
    };
    if let Err(err) = open_url(&format!("plumecord:search/{id}\n{text}")) {
        write(
            Level::Warn,
            &format!("search menu: the search did not open ({})", err.name()),
        );
    }
}

pub fn enable(toggle: Toggle) -> Result<(), &'static str> {
    let (switch, missing) = match toggle {
        Toggle::OpenInApp => ("open-in-app-spotify", NO_LINKS),
        Toggle::AlwaysTrust => ("skip-link-warning", NO_LINKS),
        Toggle::ReplaceGoogleSearch => (
            "search-engine-duckduckgo",
            "Search with Google was not found in this Discord version, so it stays",
        ),
        Toggle::ReplyTimestamp => (
            "reply-timestamps",
            "the line above a reply was not found in this Discord version, so it shows no time",
        ),
        Toggle::UrlHighlighter => (
            "link-color-ffffff-example.com",
            "links in messages were not found in this Discord version, so they keep their color",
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
                .filter(|app| !matches!(setting(app), Value::Switch(false)))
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
        wanted.extend(one_engine().map(|id| format!("search-engine-{id}")));
    }
    if is_on(Toggle::ReplyTimestamp) {
        wanted.push("reply-timestamps".to_owned());
    }
    if is_on(Toggle::UrlHighlighter) {
        let colors = color_switches(&text(PATTERNS));
        if !colors.is_empty() {
            for (key, switch) in [
                (BOLD, "link-colors-bold"),
                (EVERYWHERE, "link-colors-everywhere"),
            ] {
                if is_set(key) {
                    wanted.push(switch.to_owned());
                }
            }
        }
        wanted.extend(colors);
    }
    wanted
}
