#![forbid(unsafe_code)]

mod apply;
mod convert;
mod locate;
mod plan;
mod read;
mod reasons;
mod store;

pub use apply::choices;
pub use convert::{Chosen, SettingKind, Skip, Specs, convert};
pub use locate::{Install, Kind, Roots, find};
pub use plan::{Change, Pending, Plan, Section, Target, bundled_off, plan, render};
pub use read::{MAX_BYTES, Plugin, ReadError, Setup, Theme, Withheld, looks_secret, parse, read};
pub use reasons::{is_internal, reason};
pub use store::{
    Arrived, BACKUPS, KEEP, STATE_FILE, State, and_list, arrived, forget_themes, keep_theme,
    kept_themes, latest, note_themes, noted_themes, put_back_themes, restore, settle,
    should_prompt, snapshot, take_back_themes, undo, write_atomic,
};
