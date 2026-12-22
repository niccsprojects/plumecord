use std::cell::RefCell;

use crate::links::volume_step;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::{Toggle, is_on, opening};

const VOLUME: &str = "volume";
const VOLUME_DEFAULT: f64 = 10.0;

struct Part {
    key: &'static str,
    switch: &'static str,
    title: &'static str,
    description: &'static str,
}

const YOUTUBE: [Part; 2] = [
    Part {
        key: "blockAds",
        switch: "youtube-block-ads",
        title: "Block ads",
        description: "A video can take a few seconds longer to start",
    },
    Part {
        key: "fixBlockedEmbeds",
        switch: "youtube-unblock",
        title: "Restore blocked videos",
        description: "Plays videos their owner blocks in Discord, for example UMG",
    },
];

thread_local! {
    static HELD: RefCell<Vec<(String, Switch)>> = const { RefCell::new(Vec::new()) };
}

pub fn settings() -> Vec<Spec> {
    let mut specs = YOUTUBE
        .iter()
        .map(|part| Spec {
            key: part.key.to_owned(),
            title: part.title.to_owned(),
            description: Some(part.description.to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: true,
                holds: None,
            }),
        })
        .collect::<Vec<_>>();
    specs.push(Spec {
        key: VOLUME.to_owned(),
        title: "Volume".to_owned(),
        description: Some("From 0 to 100 percent, in steps of 5".to_owned()),
        kind: Kind::Number(VOLUME_DEFAULT),
    });
    specs
}

fn volume_switch() -> String {
    let percent = match setting(VOLUME) {
        Value::Number(percent) => percent,
        _ => VOLUME_DEFAULT,
    };
    format!("spotify-embed-volume-{}", volume_step(percent))
}

pub fn youtube() -> Result<(), &'static str> {
    take(YOUTUBE[0].switch)
        .map(drop)
        .map_err(|_| "the players in embeds were not found in this Discord build, so YouTube's stay as they are")
}

pub fn spotify() -> Result<(), &'static str> {
    take(&volume_switch())
        .map(drop)
        .map_err(|_| "the players in embeds were not found in this Discord build, so Spotify's stay as they are")
}

pub fn sync() {
    let mut wanted = YOUTUBE
        .iter()
        .filter(|part| {
            is_on(Toggle::BetterYouTubeEmbeds) && !matches!(setting(part.key), Value::Switch(false))
        })
        .map(|part| part.switch.to_owned())
        .collect::<Vec<_>>();
    if is_on(Toggle::FixSpotifyEmbeds) {
        wanted.push(volume_switch());
    }
    wanted.extend(opening::wanted());
    HELD.with_borrow_mut(|held| {
        for name in &wanted {
            if held.iter().any(|(known, _)| known == name) {
                continue;
            }
            match take(name) {
                Ok(switch) => held.push((name.clone(), switch)),
                Err(err) => write(Level::Warn, &format!("{name}: {}", err.name())),
            }
        }
        held.retain(|(known, _)| wanted.contains(known));
    });
}
