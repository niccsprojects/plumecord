use plumecord_sdk::Unavailable;

use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::{Toggle, fields, is_on};

const STATUS: &str = "statusWhilePlaying";
const KEY: &str = "sunbird:playing";
const STATUSES: [(&str, &str); 2] = [("dnd", "Do Not Disturb"), ("idle", "Idle")];

pub fn settings() -> Spec {
    fields::select(
        STATUS,
        "Status while you play",
        "A change counts from the next game",
        &STATUSES,
    )
}

pub fn enable() -> Result<(), Unavailable> {
    storage::get(KEY).map(drop).ok_or_else(|| {
        Unavailable::from("your games or your status were not found in this Discord version")
    })
}

pub fn sync() {
    let picked = fields::text_of(STATUS);
    let status = STATUSES
        .iter()
        .map(|&(status, _)| status)
        .find(|&status| status == picked)
        .unwrap_or(STATUSES[0].0);
    let wanted = if is_on(Toggle::AutoDNDWhilePlaying) {
        format!("\"{status}\"")
    } else {
        "null".to_owned()
    };
    if storage::set(KEY, &wanted).is_err() && is_on(Toggle::AutoDNDWhilePlaying) {
        write(Level::Warn, "the status can't follow your games");
    }
}
