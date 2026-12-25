use std::collections::{BTreeMap, BTreeSet};

use plumecord_manifest::{Backend, Grant, Index, Module, Risk, Source, Status, Toggle, Upstream};

use crate::search::matches;

pub const ACCOUNT_RISK_WARNING: &str = "Discord can see that your client is modified, and using this can put your account at risk. Turn it on anyway?";

const NEEDS_REVIEW: &str = "Needs review after an engine update";
const REPLACED: &str = "Replaced by your own copy, see Plugins";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginView {
    pub name: String,
    pub on: bool,
    pub error: Option<String>,
    pub bundled: bool,
    pub grants: BTreeSet<Grant>,
    pub switches: BTreeMap<String, bool>,
    pub unavailable: BTreeMap<String, String>,
    pub settings: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'a> {
    pub index: &'a Index,
    pub plugins: &'a [PluginView],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleCard {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub on: usize,
    pub total: usize,
    pub unavailable: usize,
    pub risks: Vec<Risk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToggleState {
    Off,
    On,
    Unavailable(String),
    Blocked(String),
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Plugin(String),
    ModuleSwitch { plugin: String, key: String },
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToggleRow {
    pub id: String,
    pub title: String,
    pub description: String,
    pub about: String,
    pub risks: Vec<Risk>,
    pub state: ToggleState,
    pub credit: Option<String>,
    pub confirm: Option<String>,
    pub third_party: bool,
    pub settings: BTreeSet<String>,
    pub enabled: bool,
    pub built_in: bool,
    pub target: Target,
}

impl ToggleRow {
    #[must_use]
    pub fn info(&self) -> String {
        let risks: Vec<_> = self
            .risks
            .iter()
            .copied()
            .filter(|risk| *risk != Risk::ThirdParty || self.third_party)
            .map(risk_label)
            .collect();
        joined(&[
            &risks.join(", "),
            self.credit.as_deref().unwrap_or_default(),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    SetEnabled {
        plugin: String,
        on: bool,
    },
    SetSwitch {
        plugin: String,
        key: String,
        on: bool,
    },
}

impl<'a> Snapshot<'a> {
    fn plugin(&self, name: &str) -> Option<&'a PluginView> {
        self.plugins
            .iter()
            .filter(|plugin| plugin.name == name)
            .max_by_key(|plugin| plugin.bundled)
    }

    fn module(&self, id: &str) -> Option<&'a Module> {
        self.index
            .modules
            .iter()
            .find(|module| module.id.as_str() == id)
    }
}

fn shipped(module: &Module) -> impl Iterator<Item = &Toggle> {
    module
        .toggles
        .iter()
        .filter(|toggle| toggle.status == Status::Shipped)
}

fn native(module: &Module) -> impl Iterator<Item = &Toggle> {
    module
        .toggles
        .iter()
        .filter(|toggle| toggle.status == Status::Native)
}

fn backing<'a>(module: &'a Module, toggle: &'a Toggle) -> (&'a str, &'a BTreeSet<Grant>) {
    match &toggle.backend {
        Backend::Module => (module.id.as_str(), &module.grants),
        Backend::SunbirdPlugin { name, grants } => (name, grants),
    }
}

fn switch_on(view: &PluginView, toggle: &Toggle) -> bool {
    view.switches
        .get(toggle.id.as_str())
        .copied()
        .unwrap_or(toggle.default)
}

fn state(snapshot: &Snapshot<'_>, module: &Module, toggle: &Toggle) -> ToggleState {
    let (name, declared) = backing(module, toggle);
    let Some(view) = snapshot.plugin(name) else {
        return ToggleState::Missing;
    };
    if !view.bundled {
        return ToggleState::Blocked(REPLACED.to_owned());
    }
    if !exceeds(declared, &view.grants).is_empty() {
        return ToggleState::Blocked(NEEDS_REVIEW.to_owned());
    }
    let module_switch = toggle.backend == Backend::Module;
    if module_switch && !switch_on(view, toggle) {
        return ToggleState::Off;
    }
    if let Some(error) = &view.error {
        return ToggleState::Unavailable(error.clone());
    }
    if !view.on {
        return ToggleState::Off;
    }
    match view.unavailable.get(toggle.id.as_str()) {
        Some(reason) if module_switch => ToggleState::Unavailable(reason.clone()),
        _ => ToggleState::On,
    }
}

fn credit(upstream: &Upstream) -> String {
    let authors = upstream.authors.join(", ");
    let source = match upstream.source {
        Source::Plumecord if authors.is_empty() => return "Made for Plumecord".to_owned(),
        Source::Plumecord => return format!("Made for Plumecord by {authors}"),
        Source::Vencord => "Vencord",
        Source::Equicord => "Equicord",
        Source::Sunbird => "Sunbird",
        Source::BetterDiscord => "BetterDiscord",
    };
    if authors.is_empty() {
        format!("From {} ({source})", upstream.plugin)
    } else {
        format!("From {} by {authors} ({source})", upstream.plugin)
    }
}

#[must_use]
pub fn joined(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

fn filled(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

#[must_use]
pub fn version_line(version: Option<&str>, author: Option<&str>) -> String {
    match (filled(version), filled(author)) {
        (Some(version), Some(author)) => format!("Version {version} by {author}"),
        (Some(version), None) => format!("Version {version}"),
        (None, Some(author)) => format!("By {author}"),
        (None, None) => String::new(),
    }
}

fn row(snapshot: &Snapshot<'_>, module: &Module, toggle: &Toggle) -> ToggleRow {
    let (name, _) = backing(module, toggle);
    let view = snapshot.plugin(name).filter(|view| view.bundled);
    ToggleRow {
        id: toggle.id.0.clone(),
        title: toggle.title.clone(),
        description: toggle.description.clone(),
        about: toggle.shows.clone(),
        risks: toggle.risk.iter().copied().collect(),
        state: state(snapshot, module, toggle),
        credit: toggle.upstream.as_ref().map(credit),
        third_party: toggle.third_party(),
        confirm: if toggle.risk.contains(&Risk::AccountRisk) {
            Some(ACCOUNT_RISK_WARNING.to_owned())
        } else {
            toggle.confirm.clone()
        },
        settings: view
            .into_iter()
            .flat_map(|view| &view.settings)
            .filter(|key| module.shows_setting(toggle, key))
            .cloned()
            .collect(),
        enabled: view.is_some_and(|view| {
            (view.on || view.error.is_some())
                && (toggle.backend != Backend::Module || switch_on(view, toggle))
        }),
        built_in: false,
        target: match &toggle.backend {
            Backend::Module => Target::ModuleSwitch {
                plugin: module.id.0.clone(),
                key: toggle.id.0.clone(),
            },
            Backend::SunbirdPlugin { name, .. } => Target::Plugin(name.clone()),
        },
    }
}

fn built_in_row(module: &Module, toggle: &Toggle) -> ToggleRow {
    ToggleRow {
        id: toggle.id.0.clone(),
        title: toggle.title.clone(),
        description: toggle.shows.clone(),
        about: String::new(),
        risks: Vec::new(),
        state: ToggleState::Off,
        credit: None,
        confirm: None,
        third_party: false,
        settings: BTreeSet::new(),
        enabled: false,
        built_in: true,
        target: Target::ModuleSwitch {
            plugin: module.id.0.clone(),
            key: toggle.id.0.clone(),
        },
    }
}

fn hit(module: &Module, toggle: &Toggle, query: &str) -> bool {
    let mut fields = vec![
        module.name.as_str(),
        module.summary.as_str(),
        toggle.title.as_str(),
        toggle.description.as_str(),
        toggle.id.as_str(),
    ];
    fields.extend(
        toggle
            .upstream
            .as_ref()
            .map(|upstream| upstream.plugin.as_str()),
    );
    if let Backend::SunbirdPlugin { name, .. } = &toggle.backend {
        fields.push(name);
    }
    matches(query, &fields)
}

#[must_use]
pub fn cards(snapshot: &Snapshot<'_>, query: &str) -> Vec<ModuleCard> {
    snapshot
        .index
        .modules
        .iter()
        .filter(|module| {
            shipped(module)
                .chain(native(module))
                .any(|toggle| hit(module, toggle, query))
        })
        .map(|module| {
            let rows: Vec<_> = shipped(module)
                .map(|toggle| row(snapshot, module, toggle))
                .collect();
            let count = |wanted: fn(&ToggleState) -> bool| {
                rows.iter().filter(|row| wanted(&row.state)).count()
            };
            ModuleCard {
                id: module.id.0.clone(),
                name: module.name.clone(),
                summary: module.summary.clone(),
                on: count(|state| *state == ToggleState::On),
                total: rows.len(),
                unavailable: count(|state| {
                    matches!(state, ToggleState::Unavailable(_) | ToggleState::Blocked(_))
                }),
                risks: rows
                    .iter()
                    .flat_map(|row| row.risks.iter().copied())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
            }
        })
        .collect()
}

#[must_use]
pub fn page(snapshot: &Snapshot<'_>, module: &str, query: &str) -> Option<Vec<ToggleRow>> {
    let module = snapshot.module(module)?;
    Some(
        shipped(module)
            .filter(|toggle| hit(module, toggle, query))
            .map(|toggle| row(snapshot, module, toggle))
            .chain(
                native(module)
                    .filter(|toggle| hit(module, toggle, query))
                    .map(|toggle| built_in_row(module, toggle)),
            )
            .collect(),
    )
}

fn titles(snapshot: &Snapshot<'_>, wanted: fn(&ToggleState) -> bool) -> Vec<String> {
    snapshot
        .index
        .modules
        .iter()
        .flat_map(|module| shipped(module).map(move |toggle| (module, toggle)))
        .filter(|(module, toggle)| wanted(&state(snapshot, module, toggle)))
        .map(|(_, toggle)| toggle.title.clone())
        .collect()
}

#[must_use]
pub fn turned_on(snapshot: &Snapshot<'_>) -> Vec<String> {
    titles(snapshot, |state| *state == ToggleState::On)
}

#[must_use]
pub fn not_working(snapshot: &Snapshot<'_>) -> Vec<String> {
    titles(snapshot, |state| {
        matches!(state, ToggleState::Unavailable(_))
    })
}

#[must_use]
pub fn third_party<'a>(snapshot: &Snapshot<'a>) -> Vec<&'a PluginView> {
    snapshot
        .plugins
        .iter()
        .filter(|plugin| {
            !plugin.bundled
                || snapshot.index.toggle_for_plugin(&plugin.name).is_none()
                    && snapshot.module(&plugin.name).is_none()
        })
        .collect()
}

fn siblings<'a>(module: Option<&'a Module>, key: &'a str) -> impl Iterator<Item = &'a Toggle> {
    module
        .into_iter()
        .flat_map(shipped)
        .filter(move |toggle| toggle.backend == Backend::Module && toggle.id.as_str() != key)
}

#[must_use]
pub fn calls(snapshot: &Snapshot<'_>, target: &Target, on: bool) -> Vec<Call> {
    let (plugin, key) = match target {
        Target::Plugin(plugin) => {
            return vec![Call::SetEnabled {
                plugin: plugin.clone(),
                on,
            }];
        }
        Target::ModuleSwitch { plugin, key } => (plugin, key),
    };
    let view = snapshot.plugin(plugin);
    let module = snapshot.module(plugin);
    if module.is_some_and(|module| native(module).any(|toggle| toggle.id.as_str() == key)) {
        return Vec::new();
    }
    let running = view.is_some_and(|view| view.on);
    let set = Call::SetSwitch {
        plugin: plugin.clone(),
        key: key.clone(),
        on,
    };
    let enabled = |on| Call::SetEnabled {
        plugin: plugin.clone(),
        on,
    };
    if on {
        if running {
            return vec![set];
        }
        let mut calls: Vec<Call> = siblings(module, key)
            .filter(|toggle| {
                toggle.default
                    && view.is_none_or(|view| !view.switches.contains_key(toggle.id.as_str()))
            })
            .map(|toggle| Call::SetSwitch {
                plugin: plugin.clone(),
                key: toggle.id.0.clone(),
                on: false,
            })
            .collect();
        calls.extend([enabled(true), set]);
        return calls;
    }
    let others_on =
        view.is_some_and(|view| siblings(module, key).any(|toggle| switch_on(view, toggle)));
    if running && !others_on {
        vec![set, enabled(false)]
    } else {
        vec![set]
    }
}

#[must_use]
pub fn exceeds(declared: &BTreeSet<Grant>, actual: &BTreeSet<Grant>) -> BTreeSet<Grant> {
    actual.difference(declared).copied().collect()
}

#[must_use]
pub const fn risk_label(risk: Risk) -> &'static str {
    match risk {
        Risk::Cosmetic => "Cosmetic",
        Risk::ReadsData => "Reads data",
        Risk::SendsRequests => "Sends requests",
        Risk::ThirdParty => "Third-party service",
        Risk::AccountRisk => "Account risk",
    }
}
