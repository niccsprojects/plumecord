use std::collections::BTreeSet;

use crate::error::ManifestError;
use crate::model::{Backend, Grant, Module, Risk, Rule, Status, Toggle};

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
    "FontLoader",
    "OpenInMpv",
    "BetterAudioPlayer",
];

pub const SECRET_KEY_PARTS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "apikey",
    "authkey",
    "credential",
    "cookie",
    "webhook",
    "authorization",
    "privatekey",
    "session",
    "oauth",
];

#[must_use]
pub fn is_secret_key(key: &str) -> bool {
    let folded: String = key
        .chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect();
    SECRET_KEY_PARTS.iter().any(|part| folded.contains(part))
}

pub const PLAIN_KEYS: &[(&str, &str)] = &[
    ("MoreUserTags", "showWebhookTagFully"),
    ("MoreUserTags", "tagSettings.WEBHOOK"),
    ("MoreUserTags", "tagSettings.WEBHOOK.text"),
    ("MoreUserTags", "tagSettings.WEBHOOK.showInChat"),
    ("MoreUserTags", "tagSettings.WEBHOOK.showInNotChat"),
];

#[must_use]
pub fn is_plain_key(plugin: &str, key: &str) -> bool {
    PLAIN_KEYS.contains(&(plugin, key))
}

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
    let toggles = || module.toggles.iter();
    check_ids(module)?;
    check_excluded(module)?;
    if let Some(toggle) = toggles().find(|toggle| !explains_itself(toggle)) {
        return Err(ManifestError::MissingShows(toggle.id.0.clone()));
    }
    check_text(module)?;
    toggles().try_for_each(check_risk)?;
    toggles().try_for_each(check_confirm)?;
    toggles().try_for_each(|toggle| check_import(module, toggle))?;
    toggles().try_for_each(check_native)?;
    toggles().try_for_each(|toggle| check_grants(module, toggle))?;
    check_native_grant(module)?;
    toggles().try_for_each(|toggle| check_risk_of_grants(module, toggle))
}

fn check_ids(module: &Module) -> Result<(), ManifestError> {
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
    Ok(())
}

fn check_excluded(module: &Module) -> Result<(), ManifestError> {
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
        .chain(toggle.vencord.iter().map(String::as_str))
    });
    if let Some(name) = std::iter::once(module.id.as_str())
        .chain(names)
        .find(|name| is_excluded(name))
    {
        return Err(ManifestError::Excluded(name.to_owned()));
    }
    Ok(())
}

fn check_native_grant(module: &Module) -> Result<(), ManifestError> {
    if module.grants.contains(&Grant::Native) {
        return Err(ManifestError::NativeGrant(module.id.0.clone()));
    }
    if let Some(toggle) = module.toggles.iter().find(|toggle| {
        matches!(&toggle.backend, Backend::SunbirdPlugin { grants, .. } if grants.contains(&Grant::Native))
    }) {
        return Err(ManifestError::NativeGrant(toggle.id.0.clone()));
    }
    Ok(())
}

fn check_risk_of_grants(module: &Module, toggle: &Toggle) -> Result<(), ManifestError> {
    let required = match &toggle.backend {
        Backend::Module if toggle.status == Status::Native => BTreeSet::new(),
        Backend::Module => required_risks(
            toggle.grants.as_ref().unwrap_or(&module.grants),
            module.intercept_only || toggle.intercept_only,
        ),
        Backend::SunbirdPlugin { grants, .. } => required_risks(grants, toggle.intercept_only),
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

pub fn exclusion_key(name: &str) -> impl Iterator<Item = u8> + '_ {
    name.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| byte.to_ascii_lowercase())
}

#[must_use]
pub fn is_excluded(name: &str) -> bool {
    EXCLUDED
        .iter()
        .any(|excluded| exclusion_key(excluded).eq(exclusion_key(name)))
}

pub const SUMMARY_MAX: usize = 45;
pub const DESCRIPTION_MAX: usize = 70;
const SHOWS_MAX: usize = 200;

fn check_text(module: &Module) -> Result<(), ManifestError> {
    let over = |text: &str, most: usize| text.chars().count() > most;
    let one_line = |text: &str| !text.contains(['\n', '\r']);
    let wordy = |id: &str, problem| {
        Err(ManifestError::Wordy {
            id: id.to_owned(),
            problem,
        })
    };
    if over(&module.summary, SUMMARY_MAX) || !one_line(&module.summary) {
        return wordy(
            module.id.as_str(),
            "needs a summary of one line and at most 45 characters",
        );
    }
    for toggle in &module.toggles {
        let id = toggle.id.as_str();
        if over(&toggle.description, DESCRIPTION_MAX) || !one_line(&toggle.description) {
            return wordy(
                id,
                "needs a description of one line and at most 70 characters",
            );
        }
        if toggle.description.trim_end().ends_with('.') {
            return wordy(id, "needs a description without a period at its end");
        }
        if over(&toggle.shows, SHOWS_MAX) {
            return wordy(id, "needs a `shows` text of at most 200 characters");
        }
    }
    Ok(())
}

const EXPLAINED_MIN: usize = 20;

fn explains_itself(toggle: &Toggle) -> bool {
    let long_enough = |text: &str| text.trim().chars().count() >= EXPLAINED_MIN;
    toggle.status != Status::Shipped
        || long_enough(&toggle.description) && long_enough(&toggle.shows)
}

fn check_native(toggle: &Toggle) -> Result<(), ManifestError> {
    if toggle.status != Status::Native {
        return Ok(());
    }
    let problem = if toggle.default {
        "must default off, it has no switch"
    } else if toggle.risk != BTreeSet::from([Risk::Cosmetic]) {
        "must be labeled cosmetic, Plumecord does nothing for it"
    } else if toggle.grants.is_some() {
        "must not declare grants"
    } else if toggle.backend != Backend::Module {
        "must not name a backend"
    } else if !toggle.import.is_empty() {
        "must not hold import rules, it has no settings"
    } else if toggle.shows.trim().chars().count() < EXPLAINED_MIN {
        "needs a `shows` line of at least 20 characters saying where Discord has it"
    } else {
        return Ok(());
    };
    Err(ManifestError::NativeToggle {
        toggle: toggle.id.0.clone(),
        problem,
    })
}

fn check_grants(module: &Module, toggle: &Toggle) -> Result<(), ManifestError> {
    let Some(grants) = &toggle.grants else {
        return Ok(());
    };
    if toggle.backend != Backend::Module {
        return Err(ManifestError::ToggleGrants {
            toggle: toggle.id.0.clone(),
        });
    }
    let extra: BTreeSet<Grant> = grants.difference(&module.grants).copied().collect();
    if extra.is_empty() {
        Ok(())
    } else {
        Err(ManifestError::GrantsOutsideModule {
            toggle: toggle.id.0.clone(),
            extra,
        })
    }
}

fn check_risk(toggle: &Toggle) -> Result<(), ManifestError> {
    let id = || toggle.id.0.clone();
    if toggle.risk.is_empty() {
        return Err(ManifestError::EmptyRisk(id()));
    }
    if toggle.risk.contains(&Risk::Cosmetic) && toggle.risk.len() > 1 {
        return Err(ManifestError::CosmeticMixed(id()));
    }
    if !toggle.outside_service && !toggle.risk.contains(&Risk::ThirdParty) {
        return Err(ManifestError::OutsideService(id()));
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

const CONFIRM_MAX: usize = 200;

fn check_confirm(toggle: &Toggle) -> Result<(), ManifestError> {
    let Some(text) = &toggle.confirm else {
        return Ok(());
    };
    let length = text.trim().chars().count();
    let problem = if toggle.default {
        "must default off"
    } else if toggle.risk.contains(&Risk::AccountRisk) {
        "must not carry account-risk, which asks with its own warning"
    } else if !(EXPLAINED_MIN..=CONFIRM_MAX).contains(&length) || text.contains(['\n', '\r']) {
        "needs one line of 20 to 200 characters saying what is lost"
    } else {
        return Ok(());
    };
    Err(ManifestError::Confirm {
        toggle: toggle.id.0.clone(),
        problem,
    })
}

const SKIP_REASON_MIN: usize = 10;

fn rule_problem(rule: &Rule) -> Option<&'static str> {
    if rule.toggle.is_some() && rule.skip.is_some()
        || rule.toggle.is_none() && rule.to.is_some() == rule.skip.is_some()
    {
        return Some("needs exactly one of to and skip");
    }
    if rule
        .skip
        .as_ref()
        .is_some_and(|why| why.trim().chars().count() < SKIP_REASON_MIN)
    {
        return Some("skip needs a reason");
    }
    if !rule.same.is_empty() && rule.skip.is_none() && rule.to.is_none() {
        return Some("same belongs to a skip or a setting");
    }
    if !rule.off.is_empty() && rule.skip.is_none() {
        return Some("off belongs to a skip, for the values it leaves");
    }
    if rule.older && (rule.to.is_none() || rule.bundle) {
        return Some("older needs a setting of its own to fill");
    }
    let converters = usize::from(rule.invert)
        + usize::from(!rule.values.is_empty())
        + usize::from(rule.split.is_some())
        + usize::from(rule.lines)
        + usize::from(rule.bundle)
        + usize::from(rule.json)
        + usize::from(rule.percent);
    (converters > 1 || converters == 1 && rule.to.is_none()).then_some("one converter per rule")
}

fn check_import(module: &Module, toggle: &Toggle) -> Result<(), ManifestError> {
    let names = toggle.vencord_names();
    let failure = |key: &str, problem| ManifestError::ImportRule {
        toggle: toggle.id.0.clone(),
        key: key.to_owned(),
        problem,
    };
    for (plugin, rules) in &toggle.import {
        if !names.contains(&plugin.as_str()) {
            return Err(failure(
                plugin,
                "import names a plugin the toggle does not take over",
            ));
        }
        for (key, rule) in rules {
            if is_secret_key(key) && !is_plain_key(plugin, key) {
                return Err(ManifestError::SecretImport {
                    toggle: toggle.id.0.clone(),
                    key: key.clone(),
                });
            }
            if let Some(problem) = rule_problem(rule) {
                return Err(failure(key, problem));
            }
            if module.receiver(toggle, Some(rule)).is_none() {
                return Err(failure(key, "names no shipped toggle of its module"));
            }
        }
    }
    Ok(())
}
