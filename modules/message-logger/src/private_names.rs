use std::collections::BTreeMap;

use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::storage;
use crate::{FromJson as _, ToJson as _};

const KEY: &str = "plumecord:private-names";

#[derive(sunbird_sdk::FromJson)]
struct Given {
    names: Vec<String>,
    real: Option<String>,
}

pub struct PrivateNames(BTreeMap<String, Given>);

impl PrivateNames {
    pub fn load() -> Self {
        Self(
            storage::get(KEY)
                .and_then(|text| BTreeMap::parse(&text))
                .unwrap_or_default(),
        )
    }

    pub fn taken_out(&self, message: &str) -> Option<String> {
        if !self
            .0
            .keys()
            .any(|id| message.contains(&format!("\"{id}\"")))
        {
            return None;
        }
        let message = Json::parse(message)?;
        unname(&message, &self.0);
        Some(message.to_text())
    }
}

fn unname(value: &Json, given: &BTreeMap<String, Given>) {
    match value.kind() {
        Kind::Array => {
            for item in value.items() {
                unname(&item, given);
            }
        }
        Kind::Object => {
            let id = value.get("id").and_then(|id| id.text());
            if let Some(given) = id.and_then(|id| given.get(&id))
                && let Some(name) = value.get("global_name").and_then(|name| name.text())
                && given.names.contains(&name)
            {
                value.set("global_name", &given.real.to_json());
            }
            for (_, item) in value.entries() {
                unname(&item, given);
            }
        }
        _ => {}
    }
}
