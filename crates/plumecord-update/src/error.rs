use semver::Version;

use crate::manifest::{Channel, SafePath};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error("malformed update data: {0}")]
    Malformed(String),
    #[error("unsupported manifest schema {0}")]
    SchemaUnsupported(u32),
    #[error("manifest signature is invalid")]
    BadSignature,
    #[error("manifest is signed by an untrusted key")]
    UntrustedKey,
    #[error("manifest is for channel {got}, installed channel is {expected}")]
    ChannelMismatch { expected: Channel, got: Channel },
    #[error("manifest serial {got} is not newer than {seen}")]
    ReplayedSerial { seen: u64, got: u64 },
    #[error("manifest offers {offered}, a downgrade from {installed}")]
    Downgrade {
        installed: Version,
        offered: Version,
    },
    #[error("hash mismatch for {path}")]
    HashMismatch { path: SafePath },
    #[error("size mismatch for {path}: expected {expected} bytes, got {got}")]
    SizeMismatch {
        path: SafePath,
        expected: u64,
        got: u64,
    },
    #[error("key changes would leave no trusted key")]
    LastKeyRevoked,
}

pub fn malformed(error: impl std::fmt::Display) -> UpdateError {
    UpdateError::Malformed(error.to_string())
}
