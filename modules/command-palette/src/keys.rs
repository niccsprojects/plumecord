use crate::fields;
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};

const PREFIX: &str = "keys-";
const ACTIONS: [(&str, &str); 8] = [
    ("lyrics", "Open or close the lyrics"),
    ("play", "Play or pause"),
    ("next", "Next song"),
    ("previous", "Previous song"),
    ("channels", "Hide or show the channel list"),
    ("theme", "Next theme"),
    ("streamer", "Streamer mode on or off"),
    ("settings", "Open settings"),
];

pub fn settings() -> impl Iterator<Item = Spec> {
    ACTIONS
        .into_iter()
        .map(|(action, title)| fields::text(&format!("{PREFIX}{action}"), title, "", ""))
}

pub fn found() -> Result<(), String> {
    take("own-key-settings-Ctrl+Alt+F24")
        .map(drop)
        .map_err(|_| "Discord's keys were not found in this version".to_owned())
}

pub fn chosen() -> Vec<Switch> {
    ACTIONS
        .into_iter()
        .filter_map(|(action, _)| {
            let keys = fields::text_of(&format!("{PREFIX}{action}"));
            (!keys.is_empty()).then(|| take(&format!("own-key-{action}-{keys}")).ok())?
        })
        .collect()
}
