use std::collections::BTreeSet;
use std::fmt::{self, Write};
use std::str::FromStr;

use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{UpdateError, malformed};
use crate::trust::KeyId;

pub const SUPPORTED_SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub channel: Channel,
    pub serial: u64,
    pub version: Version,
    pub files: Vec<FileEntry>,
    #[serde(default)]
    pub downgrade_allowed_from: Vec<Version>,
    #[serde(default)]
    pub keys: KeyChanges,
}

impl Manifest {
    pub(crate) fn parse(json: &[u8]) -> Result<Self, UpdateError> {
        #[derive(Deserialize)]
        struct Schema {
            schema: u32,
        }
        let Schema { schema } = serde_json::from_slice(json).map_err(malformed)?;
        if schema != SUPPORTED_SCHEMA {
            return Err(UpdateError::SchemaUnsupported(schema));
        }
        let manifest: Self = serde_json::from_slice(json).map_err(malformed)?;
        let mut paths = BTreeSet::new();
        if let Some(entry) = manifest
            .files
            .iter()
            .find(|f| !paths.insert(f.path.as_str().to_ascii_lowercase()))
        {
            return Err(malformed(format_args!("duplicate path {}", entry.path)));
        }
        Ok(manifest)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Alpha,
    Beta,
    Stable,
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Alpha => "alpha",
            Self::Beta => "beta",
            Self::Stable => "stable",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub path: SafePath,
    pub sha256: Sha256Hex,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyChanges {
    pub add: Vec<String>,
    pub revoke: Vec<KeyId>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SafePath(String);

impl SafePath {
    pub const MAX_LEN: usize = 255;

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SafePath {
    type Error = UpdateError;

    fn try_from(path: String) -> Result<Self, Self::Error> {
        let safe = !path.is_empty()
            && path.len() <= Self::MAX_LEN
            && !path.contains(['\\', ':'])
            && !path.chars().any(|c| c.is_ascii_control())
            && path.split('/').all(safe_segment);
        if safe {
            Ok(Self(path))
        } else {
            Err(malformed(format_args!("unsafe path {path:?}")))
        }
    }
}

fn safe_segment(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1"
                        | "2"
                        | "3"
                        | "4"
                        | "5"
                        | "6"
                        | "7"
                        | "8"
                        | "9"
                        | "\u{b9}"
                        | "\u{b2}"
                        | "\u{b3}"
                )
            });
    !segment.is_empty() && !segment.ends_with(['.', ' ']) && !device
}

#[must_use]
pub fn asset_name(path: &SafePath) -> String {
    path.as_str().bytes().fold(
        String::with_capacity(path.as_str().len()),
        |mut name, byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-') {
                name.push(char::from(byte));
            } else {
                let _ = write!(name, "_{byte:02X}");
            }
            name
        },
    )
}

impl FromStr for SafePath {
    type Err = UpdateError;

    fn from_str(path: &str) -> Result<Self, Self::Err> {
        Self::try_from(path.to_owned())
    }
}

impl From<SafePath> for String {
    fn from(path: SafePath) -> Self {
        path.0
    }
}

impl fmt::Display for SafePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Hex(String);

impl Sha256Hex {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(hex(&Sha256::digest(bytes)))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Sha256Hex {
    type Error = UpdateError;

    fn try_from(hash: String) -> Result<Self, Self::Error> {
        if is_lower_hex(&hash, 64) {
            Ok(Self(hash))
        } else {
            Err(malformed(format_args!("invalid sha256 {hash:?}")))
        }
    }
}

impl FromStr for Sha256Hex {
    type Err = UpdateError;

    fn from_str(hash: &str) -> Result<Self, Self::Err> {
        Self::try_from(hash.to_owned())
    }
}

impl From<Sha256Hex> for String {
    fn from(hash: Sha256Hex) -> Self {
        hash.0
    }
}

impl fmt::Display for Sha256Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

pub fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
