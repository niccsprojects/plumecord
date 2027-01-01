use crate::fields;
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};

const CHATS: &str = "switcherChats";
const KEY: &str = "switcherKey";

pub fn settings() -> [Spec; 2] {
    [
        fields::select(
            CHATS,
            "Chats in the list",
            "",
            &[
                ("all", "Direct messages and channels"),
                ("dms", "Direct messages only"),
            ],
        ),
        fields::select(
            KEY,
            "Keys",
            "Pick the other one if you use Discord's tabs",
            &[("tab", "Ctrl+Tab"), ("q", "Ctrl+Q")],
        ),
    ]
}

pub fn hold() -> Result<Switch, String> {
    let name = format!(
        "chat-switcher-{}-{}",
        fields::text_of(CHATS),
        fields::text_of(KEY)
    );
    take(&name)
        .map_err(|_| "Discord's keys or its open chat were not found in this version".to_owned())
}
