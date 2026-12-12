#![forbid(unsafe_code)]

mod decide;
mod error;
mod manifest;
pub mod pinned;
mod trust;

pub use decide::{Decision, InstallState, apply_key_changes, decide, verify_file};
pub use error::UpdateError;
pub use manifest::{Channel, FileEntry, KeyChanges, Manifest, SafePath, Sha256Hex};
pub use trust::{KeyId, TrustStore, TrustedKey, Verified, verify_manifest};
