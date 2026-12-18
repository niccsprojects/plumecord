use std::collections::BTreeMap;

use plumecord_manifest::{Backend, Index, Module, ModuleId, Rule, Status, Toggle, ToggleId};
use plumecord_settings_ui::model::{PluginView, Snapshot, ToggleRow, ToggleState, page};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::convert::{Chosen, Skip, Specs, convert};
use crate::locate::Kind;
use crate::read::{Plugin, Setup, Theme};
use crate::reasons::{is_internal, reason};
use crate::store::and_list;

pub const LOGGER: &str = "MessageLogger";
pub const ENHANCED: &str = "MessageLoggerEnhanced";

const TITLES: [&str; 10] = [
    "Needs your confirmation",
    "Turned on",
    "Built into Discord",
    "Turned off",
    "Coming in a later update",
    "Not in Plumecord",
    "Left as they are",
    "Settings not carried over",
    "Vencord settings",
    "Themes",
];
const CONFIRM: usize = 0;
const ON: usize = 1;
const NATIVE: usize = 2;
const OFF: usize = 3;
const LATER: usize = 4;
const MISSING: usize = 5;
const LEFT: usize = 6;
const SETTINGS: usize = 7;
const CORE: usize = 8;
const THEMES: usize = 9;

#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub index: &'a Index,
    pub plugins: &'a [PluginView],
    pub specs: Option<&'a Specs>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub module: ModuleId,
    pub toggle: ToggleId,
    pub title: String,
    pub on: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pending {
    pub source: Option<Kind>,
    pub plugins: BTreeMap<String, Plugin>,
    pub themes: Vec<Theme>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub source: Kind,
    pub changes: Vec<Change>,
    pub confirm: Vec<Change>,
    pub settings: BTreeMap<String, BTreeMap<String, Chosen>>,
    pub pending: Pending,
    pub downloads: Vec<String>,
    pub report: Vec<Section>,
}

struct Draft<'a> {
    setup: &'a Setup,
    specs: Option<&'a Specs>,
    plan: Plan,
    lines: [Vec<String>; 10],
}

impl Draft<'_> {
    fn on(&self, name: &str) -> bool {
        self.setup.plugins.get(name).is_some_and(|plugin| plugin.on)
    }

    fn planned(&mut self, module: &Module, present: Vec<&str>) {
        for name in present {
            let plugin = &self.setup.plugins[name];
            if plugin.on {
                self.lines[LATER].push(format!(
                    "{name} ({}), Plumecord asks you once it arrives",
                    module.name
                ));
            }
            self.plan
                .pending
                .plugins
                .insert(name.to_owned(), plugin.clone());
        }
    }

    fn native(&mut self, module: &Module, toggle: &Toggle, present: &[&str]) {
        if present.iter().any(|name| self.on(name)) {
            self.lines[NATIVE].push(format!(
                "{} ({}): {}",
                toggle.title,
                module.name,
                toggle.shows.trim().trim_end_matches('.')
            ));
        }
    }

    fn switch(
        &mut self,
        module: &Module,
        toggle: &Toggle,
        row: &ToggleRow,
        lit: Option<&str>,
        lifted: bool,
    ) {
        let wanted = lit.is_some() || lifted;
        let place = format!("{} ({})", toggle.title, module.name);
        let change = Change {
            module: module.id.clone(),
            toggle: toggle.id.clone(),
            title: toggle.title.clone(),
            on: wanted,
        };
        if wanted && row.confirm_on {
            self.lines[CONFIRM].push(place);
            self.plan.confirm.push(change);
            return;
        }
        if wanted {
            self.lines[ON].push(match lit {
                Some(name) if name != toggle.id.as_str() => format!("{name} becomes {place}"),
                _ => place,
            });
        } else if row.enabled {
            self.lines[OFF].push(place);
        }
        self.plan.changes.push(change);
    }

    fn settings(&mut self, module: &Module, toggle: &Toggle, present: &[&str], supplier: &str) {
        let backing = match &toggle.backend {
            Backend::Module => module.id.as_str(),
            Backend::SunbirdPlugin { name, .. } => name.as_str(),
        };
        let rules = toggle.import.get(supplier);
        for (key, value) in &self.setup.plugins[supplier].settings {
            let rule = rules.and_then(|rules| rules.get(key));
            match carry(rule, value, backing, self.specs) {
                Ok((to, chosen)) => {
                    self.plan
                        .settings
                        .entry(backing.to_owned())
                        .or_default()
                        .insert(to, chosen);
                }
                Err(skip) => self.lines[SETTINGS].push(format!("{supplier} {key}: {skip}")),
            }
        }
        for other in present.iter().filter(|name| **name != supplier) {
            for key in self.setup.plugins[*other].settings.keys() {
                self.lines[SETTINGS].push(format!(
                    "{other} {key}: merged into {}, {supplier}'s settings were used",
                    toggle.title
                ));
            }
        }
    }

    fn leftovers(&mut self, index: &Index) {
        let mut internal = 0;
        for (name, plugin) in &self.setup.plugins {
            if !plugin.on || index.toggle_for_vencord(name).is_some() {
                continue;
            }
            if is_internal(name) {
                internal += 1;
            } else {
                self.lines[MISSING].push(format!(
                    "{name}: {}",
                    reason(name).unwrap_or("no Plumecord equivalent yet")
                ));
            }
        }
        if internal > 0 {
            let blocks = if internal == 1 { "block" } else { "blocks" };
            self.lines[MISSING].push(format!(
                "{internal} Vencord building {blocks}, Plumecord has its own"
            ));
        }
        for withheld in &self.setup.withheld {
            let key = withheld.plugin.as_ref().map_or_else(
                || withheld.key.clone(),
                |plugin| format!("{plugin} {}", withheld.key),
            );
            self.lines[SETTINGS].push(format!("{key}: {}", Skip::Secret));
        }
    }

    fn core(&mut self) {
        let setup = self.setup;
        if setup.auto_update.is_some() {
            self.lines[CORE].push(
                "Automatic updates are not imported, Plumecord keeps its own update setting"
                    .to_owned(),
            );
        }
        if !setup.other_core.is_empty() {
            self.lines[CORE].push(format!(
                "No Plumecord equivalent: {}",
                setup.other_core.join(", ")
            ));
        }
        if !self.plan.downloads.is_empty() {
            self.lines[THEMES].push(format!(
                "The import downloads your themes from {}",
                and_list(&self.plan.downloads)
            ));
        }
        for theme in &setup.themes {
            self.lines[THEMES].push(format!("{}: added during the import", label(theme)));
        }
        let shown = match setup.themes.len() {
            0 => None,
            1 => Some("Plumecord turns the theme on once it is added"),
            _ => {
                Some("Plumecord shows one theme at a time and turns on the first one it could add")
            }
        };
        if let Some(shown) = shown {
            self.lines[THEMES].extend([
                shown.to_owned(),
                "A theme that could not be added stays under Plumecord Settings, Themes, where Add tries again"
                    .to_owned(),
            ]);
        }
        if setup.quick_css {
            self.lines[THEMES].push("QuickCSS is not imported".to_owned());
        }
    }
}

fn label(theme: &Theme) -> &str {
    match theme {
        Theme::File { name, .. } => name,
        Theme::Link(link) => link,
    }
}

fn downloads(setup: &Setup) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for theme in &setup.themes {
        for host in setup.downloads.get(label(theme)).into_iter().flatten() {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
    }
    hosts
}

#[must_use]
pub fn plan(setup: &Setup, target: &Target<'_>) -> Plan {
    let snapshot = Snapshot {
        index: target.index,
        plugins: target.plugins,
    };
    let mut draft = Draft {
        setup,
        specs: target.specs,
        plan: Plan {
            source: setup.kind,
            changes: Vec::new(),
            confirm: Vec::new(),
            settings: BTreeMap::new(),
            pending: Pending {
                source: Some(setup.kind),
                plugins: BTreeMap::new(),
                themes: setup.themes.clone(),
            },
            downloads: downloads(setup),
            report: Vec::new(),
        },
        lines: Default::default(),
    };
    let enhanced = draft.on(ENHANCED)
        && target
            .index
            .toggle_for_vencord(ENHANCED)
            .is_some_and(|(_, toggle)| toggle.status == Status::Shipped);

    for module in &target.index.modules {
        let rows = page(&snapshot, module.id.as_str(), "").unwrap_or_default();
        for toggle in &module.toggles {
            let present: Vec<&str> = toggle
                .vencord_names()
                .into_iter()
                .filter(|name| setup.plugins.contains_key(*name))
                .collect();
            match toggle.status {
                Status::Planned => {
                    draft.planned(module, present);
                    continue;
                }
                Status::Native => {
                    draft.native(module, toggle, &present);
                    continue;
                }
                Status::Shipped => {}
            }
            let lifted = enhanced && toggle.id.as_str() == LOGGER;
            if present.is_empty() && !lifted {
                continue;
            }
            let Some(row) = rows.iter().find(|row| row.id == toggle.id.as_str()) else {
                continue;
            };
            let left = match &row.state {
                ToggleState::Blocked(why) => Some(why.as_str()),
                ToggleState::Missing => Some("not installed"),
                _ => None,
            };
            if let Some(why) = left {
                draft.lines[LEFT].push(format!("{}: {why}", toggle.title));
                continue;
            }
            let lit = present.iter().copied().find(|name| draft.on(name));
            draft.switch(module, toggle, row, lit, lifted);
            if let Some(supplier) = lit.or_else(|| present.first().copied()) {
                draft.settings(module, toggle, &present, supplier);
            }
        }
    }
    draft.leftovers(target.index);
    draft.core();

    let mut plan = draft.plan;
    plan.report = TITLES
        .into_iter()
        .zip(draft.lines)
        .filter(|(_, lines)| !lines.is_empty())
        .map(|(title, lines)| Section { title, lines })
        .collect();
    plan
}

pub fn carry(
    rule: Option<&Rule>,
    value: &Value,
    backing: &str,
    specs: Option<&Specs>,
) -> Result<(String, Chosen), Skip> {
    let rule = rule.ok_or(Skip::NoRule)?;
    let kind = match (&rule.to, specs) {
        (Some(to), Some(specs)) => Some(
            specs
                .get(backing)
                .and_then(|keys| keys.get(to))
                .ok_or(Skip::NoSetting)?,
        ),
        _ => None,
    };
    let chosen = convert(rule, value, kind)?;
    Ok((rule.to.clone().unwrap_or_default(), chosen))
}

#[must_use]
pub fn bundled_off(index: &Index) -> Vec<PluginView> {
    let mut views: BTreeMap<&str, PluginView> = BTreeMap::new();
    for module in &index.modules {
        for toggle in module
            .toggles
            .iter()
            .filter(|toggle| toggle.status == Status::Shipped)
        {
            let (name, grants) = match &toggle.backend {
                Backend::Module => (module.id.as_str(), &module.grants),
                Backend::SunbirdPlugin { name, grants } => (name.as_str(), grants),
            };
            views.entry(name).or_insert_with(|| PluginView {
                name: name.to_owned(),
                bundled: true,
                grants: grants.clone(),
                ..PluginView::default()
            });
        }
    }
    views.into_values().collect()
}

#[must_use]
pub fn render(report: &[Section]) -> String {
    report
        .iter()
        .map(|section| {
            let mut block = format!("## {}\n", section.title);
            for line in &section.lines {
                block.push_str("- ");
                block.push_str(line);
                block.push('\n');
            }
            block
        })
        .collect::<Vec<_>>()
        .join("\n")
}
