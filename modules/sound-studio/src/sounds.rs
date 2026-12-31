use std::cell::RefCell;
use std::collections::BTreeMap;

use plumecord_sdk::Unavailable;

use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::sounds::{import_file, names, silence, use_imported};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::tweaks::Held;
use crate::{ToJson as _, names::versions};

const SAVED: &str = "sounds";
const FILES: &str = "plumecord:sound/";
const PLAY: &str = "plumecord:sound/play";
const DISCORDS: &str = "discord:";
pub const FULL: u8 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Discord,
    Own,
    Off,
}

impl Source {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Discord => "discord",
            Self::Own => "own",
            Self::Off => "off",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::Discord, Self::Own, Self::Off]
            .into_iter()
            .find(|source| source.word() == word)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub source: Source,
    pub volume: u8,
}

const DEFAULT: Choice = Choice {
    source: Source::Discord,
    volume: FULL,
};

#[derive(Default)]
struct State {
    all: Vec<String>,
    chosen: BTreeMap<String, Choice>,
    held: BTreeMap<String, Vec<Held>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

pub struct Sounds;

impl Drop for Sounds {
    fn drop(&mut self) {
        drop(STATE.take());
    }
}

fn line(text: &str) -> Option<(String, Choice)> {
    let mut words = text.split(' ');
    let sound = words.next()?.to_owned();
    let source = Source::parse(words.next()?)?;
    let volume = words.next()?.parse::<u8>().ok()?.min(FULL);
    Some((sound, Choice { source, volume }))
}

fn saved() -> BTreeMap<String, Choice> {
    storage::get(SAVED)
        .and_then(|saved| Json::parse(&saved)?.text())
        .unwrap_or_default()
        .lines()
        .filter_map(line)
        .collect()
}

fn save(chosen: &BTreeMap<String, Choice>) -> bool {
    let lines = chosen
        .iter()
        .map(|(sound, choice)| format!("{sound} {} {}", choice.source.word(), choice.volume))
        .collect::<Vec<_>>();
    storage::set(SAVED, &lines.join("\n").to_json())
        .inspect_err(|err| write(Level::Warn, &format!("saving the sounds: {err:?}")))
        .is_ok()
}

pub fn start() -> Result<Sounds, Unavailable> {
    let all = names().map_err(|err| {
        Unavailable(format!(
            "Discord's sounds were not found in this Discord version ({})",
            err.name()
        ))
    })?;
    let chosen = saved();
    let sounds = chosen.keys().cloned().collect::<Vec<_>>();
    STATE.with_borrow_mut(|state| {
        state.all = all;
        state.chosen = chosen;
    });
    for sound in sounds {
        apply(&sound);
    }
    Ok(Sounds)
}

pub fn has(sound: &str) -> bool {
    STATE.with_borrow(|state| state.all.iter().any(|name| name == sound))
}

pub fn has_versions(sound: &str) -> bool {
    STATE.with_borrow(|state| versions(sound, &state.all).len() > 1)
}

pub fn choice(sound: &str) -> Choice {
    STATE.with_borrow(|state| state.chosen.get(sound).copied().unwrap_or(DEFAULT))
}

pub fn file(sound: &str) -> Option<String> {
    let name = Json::parse(&storage::get(&format!("{FILES}{sound}"))?)?.text()?;
    Some(if name.is_empty() {
        "Your file".to_owned()
    } else {
        name
    })
}

pub fn choose(sound: &str, choice: Choice) -> bool {
    let kept = STATE.with_borrow_mut(|state| {
        if state.all.is_empty() {
            return false;
        }
        if choice == DEFAULT {
            state.chosen.remove(sound);
        } else {
            state.chosen.insert(sound.to_owned(), choice);
        }
        save(&state.chosen)
    });
    apply(sound);
    kept
}

fn replace(name: &str, sound: &str, choice: Choice) -> Option<Held> {
    let volume = choice.volume;
    match choice.source {
        Source::Off => silence(name),
        Source::Own => use_imported(&format!("{name}={sound}@{volume}")),
        Source::Discord if volume < FULL => use_imported(&format!("{DISCORDS}{name}@{volume}")),
        Source::Discord => return None,
    }
    .inspect_err(|err| write(Level::Warn, &format!("{name}: {}", err.name())))
    .ok()
}

fn apply(sound: &str) {
    let choice = choice(sound);
    let held = STATE.with_borrow(|state| {
        versions(sound, &state.all)
            .into_iter()
            .filter_map(|name| replace(name, sound, choice))
            .collect::<Vec<_>>()
    });
    let old = STATE.with_borrow_mut(|state| state.held.insert(sound.to_owned(), held));
    drop(old);
}

pub async fn pick_file(sound: &str) -> Result<bool, ()> {
    let picked = import_file(sound.to_owned()).await.map_err(drop)?;
    if picked && choice(sound).source == Source::Own {
        apply(sound);
    }
    Ok(picked)
}

pub fn remove_file(sound: &str) {
    choose(
        sound,
        Choice {
            source: Source::Discord,
            ..choice(sound)
        },
    );
    storage::delete(&format!("{FILES}{sound}"));
}

pub fn listen(sound: &str) -> bool {
    let Choice { source, volume } = choice(sound);
    let asked = match source {
        Source::Off => return true,
        Source::Own => format!("{sound}@{volume}"),
        Source::Discord => format!("{DISCORDS}{sound}@{volume}"),
    };
    storage::set(PLAY, &asked.to_json()).is_ok()
}
