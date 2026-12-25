#![forbid(unsafe_code)]

mod decide;
mod discord;
mod error;
mod journal;
mod manifest;
mod packed;
pub mod pinned;
pub mod setup;
mod stage;
mod trust;

pub use decide::{
    Decision, InstallState, apply_key_changes, decide, trust_own_release, verify_file,
};
pub use discord::{DISCORD_BUILDS, DiscordBuilds};
pub use error::UpdateError;
pub use journal::{Recovery, recover};
pub use manifest::{Channel, FileEntry, KeyChanges, Manifest, SafePath, Sha256Hex, asset_name};
pub use packed::{
    APP_PACK, FEATURES_PACK, PACKS, fetch_files, pack_files, pack_of, published_name, unpack_files,
};
pub use stage::{StageError, Staged, stage};
pub use trust::{KeyId, TrustStore, TrustedKey, Verified, verify_manifest};
