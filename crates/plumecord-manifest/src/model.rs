use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use semver::Version;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ModuleId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToggleId(pub String);

impl ModuleId {
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl ToggleId {
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for ToggleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Module {
    pub id: ModuleId,
    pub name: String,
    pub summary: String,
    pub tier: Tier,
    pub version: Version,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub grants: BTreeSet<Grant>,
    #[serde(default)]
    pub intercept_only: bool,
    #[serde(default, rename = "toggle")]
    pub toggles: Vec<Toggle>,
}

impl Module {
    pub fn switches(&self) -> impl Iterator<Item = &Toggle> {
        self.toggles
            .iter()
            .filter(|toggle| toggle.status == Status::Shipped && toggle.backend == Backend::Module)
    }

    #[must_use]
    pub fn shows_setting(&self, toggle: &Toggle, setting: &str) -> bool {
        toggle.backend != Backend::Module
            || toggle.claims(setting)
            || !self.toggles.iter().any(|toggle| toggle.claims(setting))
    }

    #[must_use]
    pub fn receiver<'a>(&'a self, toggle: &'a Toggle, rule: Option<&Rule>) -> Option<&'a Toggle> {
        let Some(other) = rule.and_then(|rule| rule.toggle.as_deref()) else {
            return Some(toggle);
        };
        self.toggles
            .iter()
            .find(|toggle| toggle.id.as_str() == other && toggle.status == Status::Shipped)
    }

    #[must_use]
    pub fn unclaimed<'a>(&self, settings: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let shipped = self.switches().collect::<Vec<_>>();
        if shipped.len() < 2 {
            return Vec::new();
        }
        settings
            .into_iter()
            .filter(|key| !self.toggles.iter().any(|toggle| toggle.id.as_str() == *key))
            .filter(|key| !shipped.iter().any(|toggle| toggle.claims(key)))
            .collect()
    }

    #[must_use]
    pub fn component_grants(&self) -> BTreeSet<Grant> {
        let shipped = self
            .switches()
            .map(|toggle| toggle.grants.as_ref())
            .collect::<Option<Vec<_>>>();
        match shipped {
            Some(sets) if !sets.is_empty() => sets.into_iter().flatten().copied().collect(),
            _ => self.grants.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Tier {
    P0,
    P1,
    P2,
    P3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    Gateway,
    Rewrite,
    DiscordRead,
    DiscordWrite,
    Http,
    Messages,
    GatewaySend,
    Native,
}

impl Grant {
    #[must_use]
    pub const fn ident(self) -> &'static str {
        match self {
            Self::Gateway => "gateway",
            Self::Rewrite => "rewrite",
            Self::DiscordRead => "discord_read",
            Self::DiscordWrite => "discord_write",
            Self::Http => "http",
            Self::Messages => "messages",
            Self::GatewaySend => "gateway_send",
            Self::Native => "native",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Risk {
    Cosmetic,
    ReadsData,
    SendsRequests,
    ThirdParty,
    AccountRisk,
}

impl Risk {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cosmetic => "cosmetic",
            Self::ReadsData => "reads-data",
            Self::SendsRequests => "sends-requests",
            Self::ThirdParty => "third-party",
            Self::AccountRisk => "account-risk",
        }
    }
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Toggle {
    pub id: ToggleId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub shows: String,
    pub risk: BTreeSet<Risk>,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub paid_unlock: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    pub status: Status,
    #[serde(default)]
    pub upstream: Option<Upstream>,
    #[serde(default)]
    pub backend: Backend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<BTreeSet<Grant>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub outside_service: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub intercept_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vencord: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub import: BTreeMap<String, BTreeMap<String, Rule>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[expect(clippy::struct_excessive_bools)]
pub struct Rule {
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub skip: Option<String>,
    #[serde(default)]
    pub toggle: Option<String>,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub split: Option<String>,
    #[serde(default)]
    pub lines: bool,
    #[serde(default)]
    pub bundle: bool,
    #[serde(default)]
    pub older: bool,
    #[serde(default)]
    pub json: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub off: BTreeMap<String, String>,
}

const fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_yes(value: &bool) -> bool {
    *value
}

impl Rule {
    #[must_use]
    pub const fn switches(&self) -> bool {
        self.toggle.is_some() && self.to.is_none()
    }
}

impl Toggle {
    #[must_use]
    pub const fn backing<'a>(&'a self, module: &'a Module) -> &'a str {
        match &self.backend {
            Backend::Module => module.id.as_str(),
            Backend::SunbirdPlugin { name, .. } => name.as_str(),
        }
    }

    #[must_use]
    pub fn third_party(&self) -> bool {
        self.outside_service && self.risk.contains(&Risk::ThirdParty)
    }

    fn claims(&self, setting: &str) -> bool {
        self.settings.iter().any(|key| key == setting)
            || self
                .import
                .values()
                .flat_map(BTreeMap::values)
                .any(|rule| rule.toggle.is_none() && rule.to.as_deref() == Some(setting))
    }

    #[must_use]
    pub fn vencord_names(&self) -> Vec<&str> {
        if self.vencord.is_empty() {
            vec![self.id.as_str()]
        } else {
            self.vencord.iter().map(String::as_str).collect()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Shipped,
    Planned,
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Upstream {
    pub source: Source,
    pub plugin: String,
    #[serde(default)]
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Vencord,
    Equicord,
    Sunbird,
    BetterDiscord,
    Plumecord,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Backend {
    #[default]
    Module,
    SunbirdPlugin {
        name: String,
        #[serde(default)]
        grants: BTreeSet<Grant>,
    },
}
