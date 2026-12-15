#![forbid(unsafe_code)]

mod convert;
mod locate;
mod plan;
mod read;
mod reasons;

pub use convert::{Chosen, SettingKind, Skip, Specs, convert};
pub use locate::{Install, Kind, Roots, find};
pub use plan::{Change, Pending, Plan, Section, Target, bundled_off, plan, render};
pub use read::{MAX_BYTES, Plugin, ReadError, Setup, Theme, Withheld, looks_secret, parse, read};
pub use reasons::{is_internal, reason};
