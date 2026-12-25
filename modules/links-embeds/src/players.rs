use std::cell::RefCell;

use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Spec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::{Toggle, fields, is_on, opening};

const VOLUME: &str = "volume";
const VOLUME_DEFAULT: f64 = 10.0;
const COLOR: &str = "link-color-";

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
        title: "Play blocked videos",
        description: "Videos whose owner doesn't allow them in Discord",
    },
];

thread_local! {
    static HELD: RefCell<Vec<(String, Switch)>> = const { RefCell::new(Vec::new()) };
}

pub fn settings() -> Vec<Spec> {
    let mut specs = YOUTUBE
        .iter()
        .map(|part| fields::switch(part.key, part.title, part.description, true))
        .collect::<Vec<_>>();
    specs.push(fields::number(
        VOLUME,
        "Volume",
        "From 0 to 100 percent, for players you open next",
        VOLUME_DEFAULT,
    ));
    specs
}

fn volume_switch() -> String {
    let percent = match setting(VOLUME) {
        Value::Number(percent) if !percent.is_nan() => percent,
        _ => VOLUME_DEFAULT,
    };
    let step = (0..100_u8)
        .find(|&step| percent < f64::from(step) + 0.5)
        .unwrap_or(100);
    format!("spotify-embed-volume-{step}")
}

pub fn youtube() -> Result<(), &'static str> {
    take(YOUTUBE[0].switch)
        .map(drop)
        .map_err(|_| "the players in embeds were not found in this Discord version, so YouTube's stay as they are")
}

pub fn spotify() -> Result<(), &'static str> {
    take(&volume_switch())
        .map(drop)
        .map_err(|_| "the players in embeds were not found in this Discord version, so Spotify's stay as they are")
}

fn colors<'a>(names: impl IntoIterator<Item = &'a String>) -> impl Iterator<Item = &'a String> {
    names.into_iter().filter(|name| name.starts_with(COLOR))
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
        let known = held.iter().map(|(name, _)| name);
        if !colors(known).eq(colors(&wanted)) {
            held.retain(|(name, _)| !name.starts_with(COLOR));
        }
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
