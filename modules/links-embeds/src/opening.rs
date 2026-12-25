use std::cell::{Cell, RefCell};

use crate::rules::{APPS, CUSTOM, ENGINES, color_switches, engine_id};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Kind, Spec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Choice as Row, MessageAction, add_message_action, open_url,
};
use crate::{Hook, Toggle, fields, is_on};

const DOMAIN: &str = "domain";
const FILE: &str = "file";
const PROGRAMS_SWITCH: &str = "skip-file-warning";
const POINTED_REPLIES: &str = "load-pointed-replies";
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

pub fn settings() -> Vec<Spec> {
    let mut specs = APPS
        .iter()
        .zip(TITLES)
        .map(|(app, title)| {
            fields::switch(app, title, &format!("Open {title} links in the app"), true)
        })
        .collect::<Vec<_>>();
    specs.push(fields::switch(
        DOMAIN,
        "Websites",
        "Any website opens without asking, programs and .zip files still ask",
        true,
    ));
    let programs = take(PROGRAMS_SWITCH).is_ok();
    PROGRAMS.set(programs);
    specs.push(fields::switch(
        FILE,
        "Programs too",
        if programs {
            "Files that can harm your PC, .zip too, open at once. Needs Websites"
        } else {
            "Not available on this Discord version, programs always ask"
        },
        false,
    ));
    let engines = [(OFF, "Choose each time"), (CUSTOM, "My own engine")]
        .into_iter()
        .chain(ENGINES.iter().map(|&engine| (engine, engine)))
        .collect::<Vec<_>>();
    specs.push(fields::select(
        ENGINE,
        "Search engine",
        "Used by Search Text in the right-click menu",
        &engines,
    ));
    specs.push(fields::text(
        ENGINE_NAME,
        "Name of my own engine",
        "When empty, the menu shows its website",
        "",
    ));
    specs.push(fields::text(
        ENGINE_ADDRESS,
        "Address of my own engine",
        "Starts with https://. Your text goes to %s, or to the end",
        "",
    ));
    specs.push(Spec {
        key: PATTERNS.to_owned(),
        title: "Websites and colors".to_owned(),
        description: Some(
            "* stands for any text. The first one that fits a link counts".to_owned(),
        ),
        kind: Kind::Multiline(String::new()),
    });
    specs.push(fields::switch(
        BOLD,
        "Bold links",
        "Links with a color are bold too",
        false,
    ));
    specs.push(fields::switch(
        EVERYWHERE,
        "Embeds and named links",
        "Links in embeds and links behind other text get their color too",
        false,
    ));
    specs
}

fn one_engine() -> Option<String> {
    engine_id(
        &fields::text_of(ENGINE),
        &fields::text_of(ENGINE_ADDRESS),
        &fields::text_of(ENGINE_NAME),
    )
}

fn engines() -> Vec<Engine> {
    let known = ENGINES.iter().map(|engine| Engine {
        label: (*engine).to_owned(),
        id: engine.to_ascii_lowercase(),
    });
    let own = engine_id(
        CUSTOM,
        &fields::text_of(ENGINE_ADDRESS),
        &fields::text_of(ENGINE_NAME),
    )
    .map(|id| {
        let name = fields::text_of(ENGINE_NAME).trim().to_owned();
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
        Toggle::ValidReply => (
            POINTED_REPLIES,
            "this Discord version doesn't say when you point at a reply, so missing ones stay missing",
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
        if PROGRAMS.get() && fields::is_on(FILE) {
            wanted.push(PROGRAMS_SWITCH.to_owned());
        }
    }
    if is_on(Toggle::ReplaceGoogleSearch) {
        wanted.extend(one_engine().map(|id| format!("search-engine-{id}")));
    }
    if is_on(Toggle::ValidReply) {
        wanted.push(POINTED_REPLIES.to_owned());
    }
    if is_on(Toggle::ReplyTimestamp) {
        wanted.push("reply-timestamps".to_owned());
    }
    if is_on(Toggle::UrlHighlighter) {
        let colors = color_switches(&fields::text_of(PATTERNS));
        if !colors.is_empty() {
            for (key, switch) in [
                (BOLD, "link-colors-bold"),
                (EVERYWHERE, "link-colors-everywhere"),
            ] {
                if fields::is_on(key) {
                    wanted.push(switch.to_owned());
                }
            }
        }
        wanted.extend(colors);
    }
    wanted
}
