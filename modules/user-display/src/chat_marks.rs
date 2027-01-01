use std::cmp::Reverse;
use std::rc::Rc;

use crate::ToJson as _;
use crate::fields::{self, switch};
use crate::json::{text, unsigned};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{Glyph, GlyphArt, Piece};

const ON_BOTS: &str = "rolesOnBots";
const COLORED: &str = "roleColorOnIcon";
const HIDDEN: &str = "rolesNotInChat";
const AS_CHIP: &str = "sunbird:chip";
const OPAQUE: u32 = 0xFF00_0000;
const SHIELD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="black" d="M20.3 5.41h-.39c-.84 0-1.52-.65-1.52-1.46v-.3c0-.9-.77-1.65-1.71-1.65H7.31c-.94 0-1.71.74-1.71 1.65v.3c0 .81-.68 1.46-1.52 1.46H3.7c-.94 0-1.7.73-1.7 1.64v3.52l.01.49c.05 3.11.94 4.69 2.92 6.63C6.72 19.46 11.58 22 11.99 22c.41 0 5.27-2.54 7.06-4.31 1.98-1.95 2.92-3.53 2.92-6.63L22 7.05c0-.9-.76-1.64-1.7-1.64Zm-8.32.03a3.15 3.15 0 1 1-.01 6.3 3.15 3.15 0 0 1 .01-6.3Zm4.52 11.67c-.97.68-2.86 1.62-3.87 2.11-.42.2-.91.2-1.33 0a40.17 40.17 0 0 1-3.82-2.1.87.87 0 0 1-.37-.85c.42-2.69 2.46-3.21 4.89-3.21 2.43 0 4.4.68 4.87 3.08a.97.97 0 0 1-.38.98l.01-.01Z"/></svg>"#;
const BADGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" style="margin-right:2px" viewBox="0 0 24 24"></svg>"#;

const BADGES: [(u32, &str, &str); 11] = [
    (0, "Discord Staff", "5e74e9b61934fc1f67c65515d1f7e60d"),
    (
        1,
        "Partnered Server Owner",
        "3f9748e53446a137a052f3454e2de41e",
    ),
    (2, "HypeSquad Events", "bf01d1073931f921909045f3a39fd264"),
    (6, "HypeSquad Bravery", "8a88d63823d8a71cd5e390baa45efa02"),
    (
        7,
        "HypeSquad Brilliance",
        "011940fd013da3f7fb926e4a1cd2e618",
    ),
    (8, "HypeSquad Balance", "3aa41de486fa12454c3761e8e223442e"),
    (3, "Discord Bug Hunter", "2717692c7dca7289b35297368a940dd0"),
    (14, "Discord Bug Hunter", "848f79194d4be5ff5f81505cbd0ce1e6"),
    (
        17,
        "Early Verified Bot Developer",
        "6df5892e0f35b051f8b61eace34f4967",
    ),
    (9, "Early Supporter", "7060786766c9c840eb3019e725d2b358"),
    (
        18,
        "Moderator Programs Alumni",
        "fee1624003e2fee35cb398e125dc479b",
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: u64,
    name: String,
    position: u64,
    color: Option<u32>,
}

impl Named {
    pub fn read(role: &Json) -> Option<(u64, Rc<Self>)> {
        let id = unsigned(role, "id")?;
        let color = role
            .get("colors")
            .and_then(|colors| unsigned(&colors, "primary_color"))
            .or_else(|| unsigned(role, "color"))
            .and_then(|color| u32::try_from(color).ok())
            .filter(|&color| color != 0);
        let named = Self {
            id,
            name: text(role, "name")?,
            position: unsigned(role, "position").unwrap_or_default(),
            color,
        };
        Some((id, Rc::new(named)))
    }

    pub const fn rank(&self) -> (u64, Reverse<u64>) {
        (self.position, Reverse(self.id))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Look {
    pub bots: bool,
    pub colored: bool,
    hidden: Vec<u64>,
}

impl Look {
    pub fn read() -> Self {
        Self {
            bots: fields::is_on(ON_BOTS),
            colored: fields::is_on(COLORED),
            hidden: hidden(),
        }
    }

    pub fn hides(&self, role: u64) -> bool {
        self.hidden.contains(&role)
    }
}

fn hidden() -> Vec<u64> {
    storage::get(HIDDEN)
        .and_then(|kept| Json::parse(&kept))
        .map_or_default(|kept| kept.items().iter().filter_map(Json::unsigned).collect())
}

pub fn hide(role: u64, hide: bool) -> bool {
    let mut roles = hidden();
    roles.retain(|known| *known != role);
    if hide {
        roles.push(role);
    }
    storage::set(HIDDEN, &roles.to_json()).is_ok()
}

pub fn settings() -> Vec<Spec> {
    vec![
        switch(ON_BOTS, "Roles on bots", "For Roles in chat", false),
        switch(COLORED, "Role color on the icon", "For Roles in chat", true),
    ]
}

pub fn chip(role: &Named, colored: bool) -> Vec<Piece> {
    vec![Piece {
        text: role.name.clone(),
        color: None,
        icons: vec![Glyph {
            art: GlyphArt::Svg(SHIELD.to_owned()),
            color: role.color.filter(|_| colored).map(|color| OPAQUE | color),
            uri: Some(AS_CHIP.to_owned()),
        }],
    }]
}

pub fn known(flags: u64) -> u64 {
    BADGES
        .iter()
        .fold(0, |all, (bit, ..)| all | flags & (1 << bit))
}

pub fn badges(flags: u64) -> Vec<Piece> {
    BADGES
        .iter()
        .filter(|(bit, ..)| flags & (1 << bit) != 0)
        .enumerate()
        .map(|(at, (_, name, hash))| Piece {
            text: (*name).to_owned(),
            color: None,
            icons: vec![Glyph {
                art: GlyphArt::Svg(if at == 0 {
                    BADGE.replace("style=\"", "style=\"margin-left:3px;")
                } else {
                    BADGE.to_owned()
                }),
                color: None,
                uri: Some(format!("https://cdn.discordapp.com/badge-icons/{hash}.png")),
            }],
        })
        .collect()
}
