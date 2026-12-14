use std::collections::BTreeSet;

use crate::error::ManifestError;
use crate::model::{Backend, Grant, Module, Risk, Status, Toggle};

pub const EXCLUDED: &[&str] = &[
    "Experiments",
    "FakeNitro",
    "SpotifyCrack",
    "ScheduledMessages",
    "WaitForSlot",
    "TriviaAI",
    "FollowVoiceUser",
    "questify",
    "emoji-spam",
    "always-super",
    "canary",
];

#[cfg(feature = "toml")]
pub fn parse(toml: &str) -> Result<Module, ManifestError> {
    let module: Module =
        toml::from_str(toml).map_err(|err| ManifestError::Parse(err.to_string()))?;
    validate(&module)?;
    Ok(module)
}

#[must_use]
pub fn required_risks(grants: &BTreeSet<Grant>, intercept_only: bool) -> BTreeSet<Risk> {
    grants
        .iter()
        .filter_map(|grant| match grant {
            Grant::Gateway | Grant::Rewrite | Grant::DiscordRead | Grant::Messages => {
                Some(Risk::ReadsData)
            }
            Grant::DiscordWrite if intercept_only => Some(Risk::ReadsData),
            Grant::DiscordWrite | Grant::GatewaySend => Some(Risk::SendsRequests),
            Grant::Http => Some(Risk::ThirdParty),
            Grant::Native => None,
        })
        .collect()
}

pub fn validate(module: &Module) -> Result<(), ManifestError> {
    if !is_module_id(module.id.as_str()) {
        return Err(ManifestError::BadId(module.id.0.clone()));
    }
    for toggle in &module.toggles {
        if !is_toggle_id(toggle.id.as_str()) {
            return Err(ManifestError::BadId(toggle.id.0.clone()));
        }
        if let Some(name) = plugin_name(toggle).filter(|name| !is_module_id(name)) {
            return Err(ManifestError::BadId(name.to_owned()));
        }
        if let Some(upstream) = toggle
            .upstream
            .as_ref()
            .filter(|upstream| !is_upstream_name(&upstream.plugin))
        {
            return Err(ManifestError::BadId(upstream.plugin.clone()));
        }
    }
    let mut seen = BTreeSet::new();
    if let Some(toggle) = module
        .toggles
        .iter()
        .find(|toggle| !seen.insert(toggle.id.as_str()))
    {
        return Err(ManifestError::DuplicateToggle(toggle.id.0.clone()));
    }
    let names = module.toggles.iter().flat_map(|toggle| {
        [
            Some(toggle.id.as_str()),
            toggle
                .upstream
                .as_ref()
                .map(|upstream| upstream.plugin.as_str()),
            plugin_name(toggle),
        ]
        .into_iter()
        .flatten()
    });
    if let Some(name) = std::iter::once(module.id.as_str())
        .chain(names)
        .find(|name| is_excluded(name))
    {
        return Err(ManifestError::Excluded(name.to_owned()));
    }
    if let Some(toggle) = module
        .toggles
        .iter()
        .find(|toggle| !explains_itself(toggle))
    {
        return Err(ManifestError::MissingShows(toggle.id.0.clone()));
    }
    module.toggles.iter().try_for_each(check_risk)?;
    if module.grants.contains(&Grant::Native) {
        return Err(ManifestError::NativeGrant(module.id.0.clone()));
    }
    if let Some(toggle) = module.toggles.iter().find(|toggle| {
        matches!(&toggle.backend, Backend::SunbirdPlugin { grants, .. } if grants.contains(&Grant::Native))
    }) {
        return Err(ManifestError::NativeGrant(toggle.id.0.clone()));
    }
    module.toggles.iter().try_for_each(|toggle| {
        let required = match &toggle.backend {
            Backend::Module => required_risks(&module.grants, module.intercept_only),
            Backend::SunbirdPlugin { grants, .. } => required_risks(grants, false),
        };
        let missing: BTreeSet<Risk> = required.difference(&toggle.risk).copied().collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(ManifestError::RiskBelowGrants {
                toggle: toggle.id.0.clone(),
                missing,
            })
        }
    })
}

fn is_module_id(id: &str) -> bool {
    id.len() <= 48
        && id.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

const KEYWORDS: &[&str] = &[
    "Self", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if",
    "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

fn is_toggle_id(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && !KEYWORDS.contains(&id)
}

fn is_upstream_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b" -_.".contains(&byte))
}

fn plugin_name(toggle: &Toggle) -> Option<&str> {
    match &toggle.backend {
        Backend::Module => None,
        Backend::SunbirdPlugin { name, .. } => Some(name),
    }
}

fn exclusion_key(name: &str) -> impl Iterator<Item = u8> + '_ {
    name.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| byte.to_ascii_lowercase())
}

fn is_excluded(name: &str) -> bool {
    EXCLUDED
        .iter()
        .any(|excluded| exclusion_key(excluded).eq(exclusion_key(name)))
}

const EXPLAINED_MIN: usize = 20;

fn explains_itself(toggle: &Toggle) -> bool {
    let long_enough = |text: &str| text.trim().chars().count() >= EXPLAINED_MIN;
    toggle.status == Status::Planned
        || long_enough(&toggle.description) && long_enough(&toggle.shows)
}

fn check_risk(toggle: &Toggle) -> Result<(), ManifestError> {
    let id = || toggle.id.0.clone();
    if toggle.risk.is_empty() {
        return Err(ManifestError::EmptyRisk(id()));
    }
    if toggle.risk.contains(&Risk::Cosmetic) && toggle.risk.len() > 1 {
        return Err(ManifestError::CosmeticMixed(id()));
    }
    let account_risk = toggle.risk.contains(&Risk::AccountRisk);
    if toggle.paid_unlock && (toggle.default || !account_risk) {
        return Err(ManifestError::PaidUnlock(id()));
    }
    if account_risk && toggle.default {
        return Err(ManifestError::AccountRiskOn(id()));
    }
    Ok(())
}
