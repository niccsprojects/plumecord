use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::ManifestError;
use crate::model::{Backend, Module, Toggle};
use crate::validate::validate;

const SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub schema: u32,
    pub modules: Vec<Module>,
}

#[derive(Deserialize)]
struct Header {
    schema: u32,
}

pub fn build_index(mut modules: Vec<Module>) -> Result<Index, ManifestError> {
    modules.sort_by(|a, b| a.id.cmp(&b.id));
    if let Some(pair) = modules.windows(2).find(|pair| pair[0].id == pair[1].id) {
        return Err(ManifestError::DuplicateModule(pair[0].id.0.clone()));
    }
    let (mut toggles, mut plugins, mut vencord) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for module in &modules {
        validate(module)?;
        for toggle in &module.toggles {
            if !toggles.insert(toggle.id.as_str()) {
                return Err(ManifestError::DuplicateToggle(toggle.id.0.clone()));
            }
            if let Backend::SunbirdPlugin { name, .. } = &toggle.backend
                && !plugins.insert(name.as_str())
            {
                return Err(ManifestError::PluginClaimedTwice(name.clone()));
            }
            if let Some(name) = toggle
                .vencord_names()
                .into_iter()
                .find(|name| !vencord.insert(*name))
            {
                return Err(ManifestError::VencordNameClaimedTwice(name.to_owned()));
            }
        }
    }
    Ok(Index {
        schema: SCHEMA,
        modules,
    })
}

impl Index {
    pub fn from_json(bytes: &[u8]) -> Result<Self, ManifestError> {
        let parse = |err: serde_json::Error| ManifestError::Parse(err.to_string());
        let header: Header = serde_json::from_slice(bytes).map_err(parse)?;
        if header.schema != SCHEMA {
            return Err(ManifestError::SchemaUnsupported(header.schema));
        }
        let index: Self = serde_json::from_slice(bytes).map_err(parse)?;
        build_index(index.modules)
    }

    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("an index always serializes")
    }

    #[must_use]
    pub fn toggle_for_vencord(&self, name: &str) -> Option<(&Module, &Toggle)> {
        self.toggles()
            .find(|(_, toggle)| toggle.vencord_names().contains(&name))
    }

    fn toggles(&self) -> impl Iterator<Item = (&Module, &Toggle)> {
        self.modules
            .iter()
            .flat_map(|module| module.toggles.iter().map(move |toggle| (module, toggle)))
    }

    #[must_use]
    pub fn toggle_for_plugin(&self, plugin: &str) -> Option<(&Module, &Toggle)> {
        self.toggles().find(|(_, toggle)| {
                matches!(&toggle.backend, Backend::SunbirdPlugin { name, .. } if name == plugin)
            })
    }
}
