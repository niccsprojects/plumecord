use std::collections::{BTreeMap, BTreeSet};

use plumecord_manifest::{Backend, Index, Module, Status, Toggle, ToggleId};
use serde_json::{Map, Value, json};

use crate::plan::{Change, Plan};

type Object = Map<String, Value>;

#[must_use]
pub fn choices(
    current: &[u8],
    plan: &Plan,
    confirmed: &BTreeSet<ToggleId>,
    index: &Index,
) -> Vec<u8> {
    let mut top = match serde_json::from_slice(current) {
        Ok(Value::Object(top)) => top,
        _ => Object::new(),
    };
    let mut enabled = names(top.get("enabled"));
    let mut disabled = names(top.get("disabled"));
    let mut settings = match top.remove("settings") {
        Some(Value::Object(settings)) => settings,
        _ => Object::new(),
    };
    let running: BTreeSet<String> = enabled.difference(&disabled).cloned().collect();

    let mut entries: BTreeMap<String, Object> = BTreeMap::new();
    for (plugin, chosen) in &plan.settings {
        let kept = module_keys(index, plugin);
        let mut entry = take(&mut settings, plugin);
        entry.retain(|key, _| kept.contains(&key.as_str()));
        entry.extend(
            chosen
                .iter()
                .map(|(key, value)| (key.clone(), json!(value))),
        );
        entries.insert(plugin.clone(), entry);
    }

    let wanted: Vec<(&Module, &Toggle, bool)> = plan
        .changes
        .iter()
        .map(|change| (change, change.on))
        .chain(
            plan.confirm
                .iter()
                .map(|change| (change, change.on && confirmed.contains(&change.toggle))),
        )
        .filter_map(|(change, on)| find(index, change).map(|(module, toggle)| (module, toggle, on)))
        .collect();

    let mut touched: BTreeMap<&str, &Module> = BTreeMap::new();
    for (module, toggle, on) in &wanted {
        match &toggle.backend {
            Backend::SunbirdPlugin { name, .. } => turn(&mut enabled, &mut disabled, name, *on),
            Backend::Module => {
                touched.insert(module.id.as_str(), module);
            }
        }
    }
    for (id, module) in touched {
        let entry = entries
            .entry(id.to_owned())
            .or_insert_with(|| take(&mut settings, id));
        if !running.contains(id) {
            for toggle in switches(module) {
                if switch_on(entry, toggle) {
                    entry.insert(toggle.id.0.clone(), Value::Bool(false));
                }
            }
        }
        for (_, toggle, on) in wanted
            .iter()
            .filter(|(owner, toggle, _)| owner.id == module.id && toggle.backend == Backend::Module)
        {
            entry.insert(toggle.id.0.clone(), Value::Bool(*on));
        }
        let any = switches(module).any(|toggle| switch_on(entry, toggle));
        turn(&mut enabled, &mut disabled, id, any);
    }

    settings.extend(
        entries
            .into_iter()
            .map(|(plugin, entry)| (plugin, Value::Object(entry))),
    );
    top.insert("enabled".to_owned(), json!(enabled));
    top.insert("disabled".to_owned(), json!(disabled));
    top.insert("settings".to_owned(), Value::Object(settings));
    format!("{:#}", Value::Object(top)).into_bytes()
}

fn names(value: Option<&Value>) -> BTreeSet<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn take(settings: &mut Object, plugin: &str) -> Object {
    match settings.remove(plugin) {
        Some(Value::Object(entry)) => entry,
        _ => Object::new(),
    }
}

fn find<'a>(index: &'a Index, change: &Change) -> Option<(&'a Module, &'a Toggle)> {
    let module = index
        .modules
        .iter()
        .find(|module| module.id == change.module)?;
    let toggle = module
        .toggles
        .iter()
        .find(|toggle| toggle.id == change.toggle)?;
    Some((module, toggle))
}

fn module_keys<'a>(index: &'a Index, plugin: &str) -> Vec<&'a str> {
    index
        .modules
        .iter()
        .filter(|module| module.id.as_str() == plugin)
        .flat_map(|module| &module.toggles)
        .filter(|toggle| toggle.backend == Backend::Module)
        .map(|toggle| toggle.id.as_str())
        .collect()
}

fn switches(module: &Module) -> impl Iterator<Item = &Toggle> {
    module
        .toggles
        .iter()
        .filter(|toggle| toggle.status == Status::Shipped && toggle.backend == Backend::Module)
}

fn switch_on(entry: &Object, toggle: &Toggle) -> bool {
    entry
        .get(toggle.id.as_str())
        .and_then(Value::as_bool)
        .unwrap_or(toggle.default)
}

fn turn(enabled: &mut BTreeSet<String>, disabled: &mut BTreeSet<String>, name: &str, on: bool) {
    let (into, from) = if on {
        (enabled, disabled)
    } else {
        (disabled, enabled)
    };
    from.remove(name);
    into.insert(name.to_owned());
}
