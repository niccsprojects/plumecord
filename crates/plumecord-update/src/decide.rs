use std::collections::BTreeMap;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::error::UpdateError;
use crate::manifest::{Channel, FileEntry, SafePath, Sha256Hex};
use crate::trust::{TrustStore, Verified, verify_manifest};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallState {
    pub serial: u64,
    pub version: Version,
    pub channel: Channel,
    pub trust: TrustStore,
    pub files: BTreeMap<SafePath, Sha256Hex>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    UpToDate,
    Update {
        to: Version,
        changed: Vec<FileEntry>,
    },
}

pub fn decide(verified: &Verified, state: &InstallState) -> Result<Decision, UpdateError> {
    admit(verified, state)?;
    let manifest = verified.manifest();
    let changed: Vec<FileEntry> = manifest
        .files
        .iter()
        .filter(|entry| state.files.get(&entry.path) != Some(&entry.sha256))
        .cloned()
        .collect();
    if changed.is_empty() && manifest.version == state.version {
        return Ok(Decision::UpToDate);
    }
    Ok(Decision::Update {
        to: manifest.version.clone(),
        changed,
    })
}

pub fn apply_key_changes(verified: &Verified, state: &mut InstallState) -> Result<(), UpdateError> {
    admit(verified, state)?;
    state.trust = state.trust.with_changes(&verified.manifest().keys)?;
    Ok(())
}

pub fn trust_own_release(
    state: &mut InstallState,
    manifest: &[u8],
    minisig: &str,
    pinned: &TrustStore,
) {
    if verify_manifest(manifest, minisig, &state.trust).is_err()
        && verify_manifest(manifest, minisig, pinned).is_ok()
    {
        state.trust = pinned.clone();
    }
}

fn admit(verified: &Verified, state: &InstallState) -> Result<(), UpdateError> {
    if !state.trust.contains(verified.signer()) {
        return Err(UpdateError::UntrustedKey);
    }
    let manifest = verified.manifest();
    if manifest.channel != state.channel {
        return Err(UpdateError::ChannelMismatch {
            expected: state.channel,
            got: manifest.channel,
        });
    }
    if manifest.serial <= state.serial {
        return Err(UpdateError::ReplayedSerial {
            seen: state.serial,
            got: manifest.serial,
        });
    }
    if manifest.version < state.version && !manifest.downgrade_allowed_from.contains(&state.version)
    {
        return Err(UpdateError::Downgrade {
            installed: state.version.clone(),
            offered: manifest.version.clone(),
        });
    }
    Ok(())
}

pub fn verify_file(entry: &FileEntry, bytes: &[u8]) -> Result<(), UpdateError> {
    let got = bytes.len() as u64;
    if got != entry.size {
        return Err(UpdateError::SizeMismatch {
            path: entry.path.clone(),
            expected: entry.size,
            got,
        });
    }
    if Sha256Hex::of(bytes) != entry.sha256 {
        return Err(UpdateError::HashMismatch {
            path: entry.path.clone(),
        });
    }
    Ok(())
}
