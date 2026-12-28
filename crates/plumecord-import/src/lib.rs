#![forbid(unsafe_code)]

mod apply;
mod configs;
mod convert;
mod file;
mod locate;
mod plan;
mod read;
mod reasons;
mod store;

pub use apply::{choices, starts_with};
pub use configs::{
    Config, Held, Place, add, clean_name, delete, free_name, list, place, put, recover, rename,
    set_place, stored,
};
pub use convert::{Chosen, SettingKind, Skip, Specs, convert};
pub use file::{
    ASKED, FileError, LEFT, LISTS, LOST, LeftOut, List, Loading, MAX_FILE, MISSING, NOTICED, OFF,
    ON, Saved, TEXTS, THEMED, Themes, load, loaded, log_may_shrink, save,
};
pub use locate::{Install, Kind, Roots, find};
pub use plan::{Change, Pending, Plan, Section, Target, bundled_off, plan, render};
pub use read::{MAX_BYTES, Plugin, ReadError, Setup, Withheld, looks_secret, parse, read};
pub use reasons::{is_internal, reason};
pub use store::{
    Arrival, Arrived, BACKUPS, Backup, Before, Noted, STATE_FILE, State, and_list, arrived, latest,
    newest, note, restore, restore_from, settle, should_prompt, snapshot, undo, write_atomic,
};
