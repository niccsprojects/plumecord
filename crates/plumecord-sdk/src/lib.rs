#![forbid(unsafe_code)]

mod account;
mod dates;
mod fields;
mod groups;
mod json;
mod pace;
mod relationships;
mod rows;
mod status;
mod switchboard;
mod tags;
mod times;
mod toggle;
mod web;

pub use account::{Account, AccountScope, NoFrontAccount};
pub use dates::civil;
pub use groups::{GROUP_CHATS, GroupChat};
pub use pace::{Pacer, retry_after_ms};
pub use relationships::{RELATIONSHIPS, Relationship, Relationships};
pub use status::{STATUS_KEY, Status, quoted};
pub use switchboard::Switchboard;
pub use times::TimeStyle;
pub use toggle::{ToggleSet, Unavailable};
pub use web::{avatar, default_avatar, is_discords, message_link, percent_decoded};
