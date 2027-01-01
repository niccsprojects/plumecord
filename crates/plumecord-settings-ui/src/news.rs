use std::collections::BTreeSet;

use plumecord_manifest::{Index, Status};
use serde::{Deserialize, Serialize};

pub const KNOWN_FILE: &str = "features.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub version: String,
    pub features: BTreeSet<String>,
    #[serde(default)]
    pub new: BTreeSet<String>,
}

impl Known {
    #[must_use]
    pub fn parse(json: &[u8]) -> Option<Self> {
        serde_json::from_slice(json).ok()
    }

    #[must_use]
    pub fn json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    #[must_use]
    pub fn after_start(before: Option<Self>, version: &str, index: &Index) -> Self {
        let shipped: BTreeSet<String> = index
            .modules
            .iter()
            .flat_map(|module| &module.toggles)
            .filter(|toggle| toggle.status == Status::Shipped)
            .map(|toggle| toggle.id.0.clone())
            .collect();
        let Some(before) = before else {
            return Self {
                version: version.to_owned(),
                features: shipped,
                new: BTreeSet::new(),
            };
        };
        let mut new: BTreeSet<String> = shipped.difference(&before.features).cloned().collect();
        if before.version == version || new.is_empty() {
            new.extend(before.new.intersection(&shipped).cloned());
        }
        Self {
            version: version.to_owned(),
            features: before.features.union(&shipped).cloned().collect(),
            new,
        }
    }
}
