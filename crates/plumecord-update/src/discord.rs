use semver::Version;
use serde::{Deserialize, Serialize};

use crate::decide::InstallState;
use crate::error::{UpdateError, malformed};
use crate::manifest::{SafePath, Sha256Hex};

pub const DISCORD_BUILDS: &str = "discord-builds.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordBuilds {
    pub stable: Vec<Version>,
    pub ptb: Vec<Version>,
    pub canary: Vec<Version>,
}

impl DiscordBuilds {
    pub fn installed(state: &InstallState, bytes: &[u8]) -> Result<Self, UpdateError> {
        let path: SafePath = DISCORD_BUILDS.parse()?;
        let signed = state
            .files
            .get(&path)
            .ok_or_else(|| malformed(format_args!("the release lists no {DISCORD_BUILDS}")))?;
        if Sha256Hex::of(bytes) != *signed {
            return Err(UpdateError::HashMismatch { path });
        }
        serde_json::from_slice(bytes).map_err(malformed)
    }

    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        let mut json = serde_json::to_vec_pretty(self).expect("versions always serialize");
        json.push(b'\n');
        json
    }
}
