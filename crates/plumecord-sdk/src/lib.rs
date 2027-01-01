#![forbid(unsafe_code)]

mod account;
mod dates;
mod fields;
mod groups;
mod json;
mod kept;
mod pace;
mod parts;
mod permissions;
mod readable;
mod relationships;
mod rows;
mod status;
mod switchboard;
mod tags;
mod times;
mod toggle;
mod web;

pub use account::AccountScope;
pub use dates::{DISCORD_EPOCH, civil, written_at};
pub use groups::{GROUP_CHATS, GroupChat};
pub use kept::Kept;
pub use pace::{Pacer, retry_after_ms};
pub use permissions::{ADMINISTRATOR, Overwrite, channel_permissions};
pub use readable::{readable, unmarked};
pub use relationships::{RELATIONSHIPS, Relationship, Relationships};
pub use status::{STATUS_KEY, Status, quoted};
pub use switchboard::Switchboard;
pub use times::TimeStyle;
pub use toggle::{ToggleSet, Unavailable};
pub use web::{avatar, default_avatar, is_discords, message_link, percent_decoded};

#[must_use]
pub fn in_front(event: &str) -> String {
    format!("{event}@front")
}
