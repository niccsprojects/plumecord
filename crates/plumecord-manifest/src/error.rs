use std::collections::BTreeSet;

use crate::model::{Grant, Risk};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("malformed manifest: {0}")]
    Parse(String),
    #[error(
        "malformed id `{0}`. A module or Sunbird plugin id is lowercase letters, digits and single dashes, at most 48. A toggle id is letters and digits, starts with a letter, is no Rust keyword and at most 64"
    )]
    BadId(String),
    #[error("toggle `{0}` is declared twice")]
    DuplicateToggle(String),
    #[error("toggle `{0}` has no risk label, use [\"cosmetic\"] when it reads and sends nothing")]
    EmptyRisk(String),
    #[error(
        "toggle `{0}` mixes cosmetic with other risk labels, cosmetic means it reads and sends nothing"
    )]
    CosmeticMixed(String),
    #[error("toggle `{0}` rules out an outside service but has no third-party label")]
    OutsideService(String),
    #[error("toggle `{0}` is a paid unlock, so it must default off and carry account-risk")]
    PaidUnlock(String),
    #[error("toggle `{0}` carries account-risk, so it must default off")]
    AccountRiskOn(String),
    #[error("toggle `{toggle}` asks before it turns on, so it {problem}")]
    Confirm {
        toggle: String,
        problem: &'static str,
    },
    #[error(
        "toggle `{toggle}` is missing the risk labels {} its grants need. Add them to its risk, or give the toggle its own grants when it needs fewer than the module",
        labels(missing)
    )]
    RiskBelowGrants {
        toggle: String,
        missing: BTreeSet<Risk>,
    },
    #[error(
        "shipped toggle `{0}` needs a description and a `shows` line of at least 20 characters each"
    )]
    MissingShows(String),
    #[error("`{id}` {problem}")]
    Wordy { id: String, problem: &'static str },
    #[error("toggle `{toggle}` declares grants, which only a module-backed toggle may")]
    ToggleGrants { toggle: String },
    #[error(
        "toggle `{toggle}` declares the grants {} its module lacks",
        grants(extra)
    )]
    GrantsOutsideModule {
        toggle: String,
        extra: BTreeSet<Grant>,
    },
    #[error("native toggle `{toggle}` {problem}")]
    NativeToggle {
        toggle: String,
        problem: &'static str,
    },
    #[error("`{0}` asks for the native grant, which no module gets")]
    NativeGrant(String),
    #[error("`{0}` is excluded from Plumecord")]
    Excluded(String),
    #[error("module `{0}` is listed twice")]
    DuplicateModule(String),
    #[error("Sunbird plugin `{0}` backs more than one toggle")]
    PluginClaimedTwice(String),
    #[error("toggle `{toggle}` import rule `{key}`: {problem}")]
    ImportRule {
        toggle: String,
        key: String,
        problem: &'static str,
    },
    #[error("toggle `{toggle}` must not import `{key}`, it looks like a secret")]
    SecretImport { toggle: String, key: String },
    #[error("Vencord name `{0}` is claimed by more than one toggle")]
    VencordNameClaimedTwice(String),
    #[error("unsupported index schema {0}")]
    SchemaUnsupported(u32),
}

fn labels(risks: &BTreeSet<Risk>) -> String {
    risks
        .iter()
        .map(|risk| risk.label())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn grants(grants: &BTreeSet<Grant>) -> String {
    grants
        .iter()
        .map(|grant| grant.ident())
        .collect::<Vec<_>>()
        .join(", ")
}
