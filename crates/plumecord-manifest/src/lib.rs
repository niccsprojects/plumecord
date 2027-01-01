#![forbid(unsafe_code)]

mod codegen;
mod error;
mod index;
mod model;
mod news;
mod validate;

pub use codegen::codegen;
#[cfg(feature = "toml")]
pub use codegen::emit;
pub use error::ManifestError;
pub use index::{Index, build_index};
pub use model::{
    Backend, Grant, Module, ModuleId, Risk, Rule, Source, Status, Tier, Toggle, ToggleId, Upstream,
};
pub use news::{About, NEWS_FILE, News, is_newer};
#[cfg(feature = "toml")]
pub use validate::parse;
pub use validate::{
    DESCRIPTION_MAX, EXCLUDED, SECRET_KEY_PARTS, SUMMARY_MAX, exclusion_key, is_excluded,
    is_plain_key, is_secret_key, required_risks, validate,
};
