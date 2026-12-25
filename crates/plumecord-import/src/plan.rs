use std::collections::BTreeMap;

use plumecord_manifest::{Index, Module, ModuleId, Rule, Status, Toggle, ToggleId, exclusion_key};
use plumecord_settings_ui::model::{PluginView, Snapshot, ToggleRow, ToggleState, backing, page};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::convert::{Chosen, Skip, Specs, bundled, convert, loses_nothing, plain};
use crate::locate::Kind;
use crate::read::{Plugin, Setup};
use crate::reasons::{TRANSLATE_KEY, elsewhere, is_internal, reason};
use crate::store::and_list;

pub const LOGGER: &str = "MessageLogger";
pub const ENHANCED: &str = "MessageLoggerEnhanced";

const TITLES: [&str; 10] = [
    "Needs your confirmation",
    "Turned on",
    "Built into Discord",
    "Turned off",
    "Not here yet",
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

const OWN_PARTS: &str = "needs for itself";
const LATER_NOTE: &str = "If one of them comes, Plumecord asks you";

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub note: Option<&'static str>,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub source: Kind,
    pub changes: Vec<Change>,
    pub confirm: Vec<Change>,
    pub settings: BTreeMap<String, BTreeMap<String, Chosen>>,
    pub pending: Pending,
    pub report: Vec<Section>,
}

impl Plan {
    #[must_use]
    pub fn leaves_some(&self) -> bool {
        let left = [LATER, MISSING, LEFT, SETTINGS, THEMES].map(|at| TITLES[at]);
        self.report
            .iter()
            .filter(|section| left.contains(&section.title))
            .flat_map(|section| &section.lines)
            .any(|line| !line.ends_with(OWN_PARTS))
    }
}

fn label(title: &str, originals: &[&str]) -> String {
    let others: Vec<&str> = originals
        .iter()
        .copied()
        .filter(|name| !exclusion_key(name).eq(exclusion_key(title)))
        .collect();
    if others.is_empty() {
        title.to_owned()
    } else {
        format!("{title} ({})", others.join(", "))
    }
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

    fn lit<'a>(&self, present: &[&'a str]) -> Vec<&'a str> {
        present
            .iter()
            .copied()
            .filter(|name| self.on(name))
            .collect()
    }

    fn planned(&mut self, toggle: &Toggle, present: Vec<&str>) {
        let lit = self.lit(&present);
        if !lit.is_empty() {
            let place = label(&toggle.title, &lit);
            self.lines[LATER].push(match toggle.shows.trim().trim_end_matches('.') {
                "" => place,
                why => format!("{place}: {why}"),
            });
        }
        for name in present {
            self.plan
                .pending
                .plugins
                .insert(name.to_owned(), self.setup.plugins[name].clone());
        }
    }

    fn native(&mut self, toggle: &Toggle, present: &[&str]) {
        let lit = self.lit(present);
        if !lit.is_empty() {
            self.lines[NATIVE].push(format!(
                "{}: {}",
                label(&toggle.title, &lit),
                toggle.shows.trim().trim_end_matches('.')
            ));
        }
    }

    fn offer(
        &mut self,
        module: &Module,
        toggle: &Toggle,
        row: &ToggleRow,
        present: &[&str],
        lifted: bool,
    ) -> bool {
        let left = match &row.state {
            ToggleState::Blocked(why) => why.as_str(),
            ToggleState::Missing => "not installed",
            _ => {
                self.switch(module, toggle, row, present, lifted);
                return true;
            }
        };
        self.lines[LEFT].push(format!("{}: {left}", label(&toggle.title, present)));
        false
    }

    fn switch(
        &mut self,
        module: &Module,
        toggle: &Toggle,
        row: &ToggleRow,
        present: &[&str],
        lifted: bool,
    ) {
        let mut lit = self.lit(present);
        if lit.is_empty() && lifted {
            lit.push(ENHANCED);
        }
        let wanted = !lit.is_empty();
        let place = label(&toggle.title, if wanted { &lit } else { present });
        let change = Change {
            module: module.id.clone(),
            toggle: toggle.id.clone(),
            title: toggle.title.clone(),
            on: wanted,
        };
        if wanted && row.confirm.is_some() {
            self.lines[CONFIRM].push(place);
            self.plan.confirm.push(change);
            return;
        }
        if wanted {
            self.lines[ON].push(place);
        } else if row.enabled {
            self.lines[OFF].push(place);
        }
        self.plan.changes.push(change);
    }

    fn settings(
        &mut self,
        module: &Module,
        toggle: &Toggle,
        rows: &[ToggleRow],
        present: &[&str],
        supplier: &str,
    ) {
        let on = self.on(supplier);
        if let Some(note) = elsewhere(supplier).filter(|_| on) {
            self.lines[SETTINGS].push(note.to_owned());
        }
        let mut unknown = Vec::new();
        let rules = toggle.import.get(supplier);
        for (key, value) in spread(&self.setup.plugins[supplier].settings, rules) {
            let rule = rules.and_then(|rules| rules.get(&key));
            let Some(receiver) = module.receiver(toggle, rule) else {
                continue;
            };
            if !on && rule.is_some_and(|rule| rule.toggle.is_some()) {
                continue;
            }
            if rule.is_some_and(Rule::switches) {
                let row = rows.iter().find(|row| row.id == receiver.id.as_str());
                if let Some(row) = row
                    && on
                    && value.as_bool() == Some(true)
                {
                    self.offer(module, receiver, row, &[supplier], false);
                }
                continue;
            }
            let backing = receiver.backing(module);
            if let Some(to) = rule.and_then(|rule| rule.off.get(&plain(value))) {
                let settings = self.plan.settings.entry(backing.to_owned()).or_default();
                settings.insert(to.clone(), Chosen::Switch(false));
                continue;
            }
            match carry(rule, value, backing, self.specs) {
                Ok((to, chosen)) => {
                    let settings = self.plan.settings.entry(backing.to_owned()).or_default();
                    keep(settings, rule, &key, to, chosen);
                }
                Err(_) if !on || loses_nothing(rule, value) => {}
                Err(Skip::NoSetting) => unknown.push(words(&key)),
                Err(skip) => {
                    self.lines[SETTINGS].push(format!("{supplier}, {}: {skip}", words(&key)));
                }
            }
        }
        if !unknown.is_empty() {
            self.lines[SETTINGS].push(format!(
                "{supplier}: Plumecord has no setting for {}",
                and_list(&unknown)
            ));
        }
        for other in present.iter().filter(|name| **name != supplier) {
            if self.on(other) && !self.setup.plugins[*other].settings.is_empty() {
                self.lines[SETTINGS].push(format!(
                    "{other}: merged into {}, {supplier}'s settings were used",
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
                self.lines[MISSING].push(
                    reason(name).map_or_else(|| name.clone(), |why| format!("{name}: {why}")),
                );
            }
        }
        if internal > 0 {
            let parts = if internal == 1 { "part" } else { "parts" };
            self.lines[MISSING].push(format!(
                "{internal} {parts} {} {OWN_PARTS}",
                self.setup.kind.name()
            ));
        }
        for withheld in &self.setup.withheld {
            let owner = withheld.plugin.as_ref();
            if owner.is_some_and(|name| self.setup.plugins.get(name).is_some_and(|it| !it.on)) {
                continue;
            }
            let key = owner.map_or_else(
                || withheld.key.clone(),
                |plugin| format!("{plugin}, {}", words(&withheld.key)),
            );
            let why = if owner.is_some_and(|name| name == "Translate") {
                TRANSLATE_KEY.to_owned()
            } else {
                Skip::Secret.to_string()
            };
            self.lines[SETTINGS].push(format!("{key}: {why}"));
        }
    }

    fn core(&mut self) {
        let setup = self.setup;
        if setup.auto_update == Some(false) {
            self.lines[CORE].push(
                "Automatic updates stay as they are in Plumecord, you can turn them off under Updates"
                    .to_owned(),
            );
        }
        if !setup.other_core.is_empty() {
            self.lines[CORE].push(format!("Not taken over: {}", setup.other_core.join(", ")));
        }
        if setup.themes > 0 {
            self.lines[THEMES]
                .push("Vencord themes aren't supported, pick a Plumecord theme".to_owned());
        }
        if setup.quick_css {
            self.lines[THEMES].push("QuickCSS is not imported".to_owned());
        }
    }
}

fn words(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    let mut shown = String::new();
    for (at, &c) in chars.iter().enumerate() {
        if c == '.' {
            shown.push_str(", ");
            continue;
        }
        let before = at.checked_sub(1).map(|at| chars[at]);
        let next = chars.get(at + 1);
        if c.is_ascii_uppercase()
            && before.is_some_and(|before| {
                before.is_ascii_lowercase()
                    || before.is_ascii_uppercase() && next.is_some_and(char::is_ascii_lowercase)
            })
        {
            shown.push(' ');
        }
        if before.is_none_or(|before| before == '.') {
            shown.push(c.to_ascii_uppercase());
        } else {
            shown.push(c);
        }
    }
    shown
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
                ..Pending::default()
            },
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
                    draft.planned(toggle, present);
                    continue;
                }
                Status::Native => {
                    draft.native(toggle, &present);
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
            if !draft.offer(module, toggle, row, &present, lifted) {
                continue;
            }
            let lit = present.iter().copied().find(|name| draft.on(name));
            if let Some(supplier) = lit.or_else(|| present.first().copied()) {
                draft.settings(module, toggle, &rows, &present, supplier);
            }
        }
    }
    draft.leftovers(target.index);
    draft.core();

    let mut plan = draft.plan;
    plan.report = TITLES
        .into_iter()
        .zip(draft.lines)
        .enumerate()
        .filter(|(_, (_, lines))| !lines.is_empty())
        .map(|(at, (title, lines))| Section {
            title,
            note: (at == LATER).then_some(LATER_NOTE),
            lines,
        })
        .collect();
    plan
}

#[must_use]
pub fn spread<'a>(
    settings: &'a BTreeMap<String, Value>,
    rules: Option<&BTreeMap<String, Rule>>,
) -> Vec<(String, &'a Value)> {
    let mut found = Vec::new();
    let mut left: Vec<(String, &Value)> = settings
        .iter()
        .rev()
        .map(|(key, value)| (key.clone(), value))
        .collect();
    while let Some((key, value)) = left.pop() {
        let inside = format!("{key}.");
        let split = rules.is_some_and(|rules| rules.keys().any(|rule| rule.starts_with(&inside)));
        match value {
            Value::Object(parts) if split => {
                left.extend(
                    parts
                        .iter()
                        .rev()
                        .map(|(part, value)| (format!("{inside}{part}"), value)),
                );
            }
            _ => found.push((key, value)),
        }
    }
    found
}

pub fn carry(
    rule: Option<&Rule>,
    value: &Value,
    backing: &str,
    specs: Option<&Specs>,
) -> Result<(String, Chosen), Skip> {
    let rule = rule.ok_or(Skip::NoSetting)?;
    let declared = specs
        .and_then(|specs| specs.get(backing))
        .filter(|kinds| !kinds.is_empty());
    let kind = match (&rule.to, declared) {
        (Some(to), Some(kinds)) => Some(kinds.get(to).ok_or(Skip::NoSetting)?),
        _ => None,
    };
    let chosen = convert(rule, value, kind)?;
    Ok((rule.to.clone().unwrap_or_default(), chosen))
}

pub fn keep(
    settings: &mut BTreeMap<String, Chosen>,
    rule: Option<&Rule>,
    key: &str,
    to: String,
    chosen: Chosen,
) {
    let chosen = match chosen {
        Chosen::Text(rules) if rule.is_some_and(|rule| rule.bundle) => {
            bundled(settings.get(&to), key, &rules)
        }
        chosen => Some(chosen),
    };
    let Some(chosen) = chosen else {
        return;
    };
    if rule.is_some_and(|rule| rule.older) {
        settings.entry(to).or_insert(chosen);
    } else {
        settings.insert(to, chosen);
    }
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
            let (name, grants) = backing(module, toggle);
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
            if let Some(note) = section.note {
                block.push_str(note);
                block.push_str("\n\n");
            }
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
