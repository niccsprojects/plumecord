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
    pub authors: Vec<String>,
    #[serde(default)]
    pub grants: BTreeSet<Grant>,
    #[serde(default)]
    pub intercept_only: bool,
    #[serde(default, rename = "toggle")]
    pub toggles: Vec<Toggle>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Toggle {
    pub id: ToggleId,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub shows: String,
    pub risk: BTreeSet<Risk>,
    pub default: bool,
    #[serde(default)]
    pub paid_unlock: bool,
    pub status: Status,
    #[serde(default)]
    pub upstream: Option<Upstream>,
    #[serde(default)]
    pub backend: Backend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<BTreeSet<Grant>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vencord: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub import: BTreeMap<String, BTreeMap<String, Rule>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub skip: Option<String>,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub split: Option<String>,
    #[serde(default)]
    pub lines: bool,
}

impl Toggle {
    #[must_use]
    pub fn vencord_names(&self) -> Vec<&str> {
        if self.vencord.is_empty() {
            vec![self.id.as_str()]
        } else {
            self.vencord.iter().map(String::as_str).collect()
        }
    }

    #[must_use]
    pub fn explained(&self) -> String {
        format!("{} {}", self.description, self.shows)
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
