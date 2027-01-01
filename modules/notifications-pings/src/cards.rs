use std::rc::Rc;

use crate::fields;
use crate::incoming::Hooks;
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};

const CORNER: &str = "cardCorner";
const SECONDS: &str = "cardSeconds";

pub fn settings() -> Vec<Spec> {
    vec![
        fields::select(
            CORNER,
            "Corner",
            "",
            &[
                ("bottom-right", "Bottom right"),
                ("bottom-left", "Bottom left"),
                ("top-right", "Top right"),
                ("top-left", "Top left"),
            ],
        ),
        fields::select(
            SECONDS,
            "How long cards stay",
            "",
            &[("5", "5 seconds"), ("8", "8 seconds"), ("15", "15 seconds")],
        ),
    ]
}

pub fn hold() -> Result<Switch, String> {
    let name = format!(
        "message-cards-{}-{}",
        fields::text_of(CORNER),
        fields::text_of(SECONDS)
    );
    take(&name).map_err(|_| "Discord's notifications were not found in this version".to_owned())
}

pub fn hooks(incoming: Rc<Hooks>) -> Result<Rc<Hooks>, String> {
    hold().map(|_| incoming)
}
