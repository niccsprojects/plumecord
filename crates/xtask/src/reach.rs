use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use plumecord_manifest::{Backend, Grant, Index, Status};
use wasmparser::{ComponentTypeRef, Parser, Payload};

use crate::XtaskError;
use crate::sunbird::io_err;

const INTERFACES: [(&str, Option<Grant>); 24] = [
    ("types", None),
    ("entities", None),
    ("host", None),
    ("log", None),
    ("storage", None),
    ("settings", None),
    ("ui", None),
    ("tweaks", None),
    ("appearance", None),
    ("commands", None),
    ("regex", None),
    ("json", None),
    ("sounds", None),
    ("gateway", Some(Grant::Gateway)),
    ("stores", Some(Grant::Gateway)),
    ("rewrite", Some(Grant::Rewrite)),
    ("discord", Some(Grant::DiscordRead)),
    ("discord-write", Some(Grant::DiscordWrite)),
    ("http", Some(Grant::Http)),
    ("messages", Some(Grant::Messages)),
    ("native", Some(Grant::Native)),
    ("gateway-send", Some(Grant::GatewaySend)),
    ("lifecycle", None),
    ("settings-handler", None),
];

#[must_use]
pub fn implied(mut grants: BTreeSet<Grant>) -> BTreeSet<Grant> {
    if grants.contains(&Grant::Rewrite) {
        grants.insert(Grant::Gateway);
    }
    if grants.contains(&Grant::DiscordWrite) {
        grants.insert(Grant::DiscordRead);
    }
    grants
}

pub fn component_reach(bytes: &[u8]) -> Result<BTreeSet<Grant>, String> {
    let mut grants = BTreeSet::new();
    let mut depth = 0_usize;
    for payload in Parser::new(0).parse_all(bytes) {
        let imports = match payload.map_err(|err| err.to_string())? {
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => {
                depth += 1;
                continue;
            }
            Payload::End(_) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Payload::ComponentImportSection(imports) if depth == 0 => imports,
            _ => continue,
        };
        for import in imports {
            let import = import.map_err(|err| err.to_string())?;
            if !matches!(import.ty, ComponentTypeRef::Instance(_)) {
                continue;
            }
            let name = import.name.name;
            let known = name
                .strip_prefix("sunbird:plugin/")
                .and_then(|rest| rest.split('@').next())
                .and_then(|interface| INTERFACES.iter().find(|(known, _)| *known == interface));
            let Some((_, grant)) = known else {
                return Err(format!("imports `{name}`, which the host does not link"));
            };
            grants.extend(*grant);
        }
    }
    Ok(grants)
}

#[must_use]
pub fn mentioned(source: &str) -> BTreeMap<String, Grant> {
    INTERFACES
        .iter()
        .filter_map(|(interface, grant)| Some((interface.replace('-', "_"), (*grant)?)))
        .filter(|(interface, _)| source.contains(&format!("sunbird::plugin::{interface}::")))
        .collect()
}

#[must_use]
pub fn declared(index: &Index) -> BTreeMap<String, BTreeSet<Grant>> {
    let mut declared = BTreeMap::new();
    for module in &index.modules {
        for toggle in module
            .toggles
            .iter()
            .filter(|toggle| toggle.status == Status::Shipped)
        {
            let (name, grants) = match &toggle.backend {
                Backend::Module => (module.id.as_str(), module.component_grants()),
                Backend::SunbirdPlugin { name, grants } => (name.as_str(), grants.clone()),
            };
            declared.entry(name.to_owned()).or_insert(grants);
        }
    }
    declared
}

fn names(grants: &BTreeSet<Grant>) -> String {
    let names: Vec<&str> = grants.iter().map(|grant| grant.ident()).collect();
    format!("[{}]", names.join(", "))
}

pub fn check_reach(
    declared: &BTreeMap<String, BTreeSet<Grant>>,
    required: &[String],
    plugins: &Path,
) -> Result<usize, XtaskError> {
    let mut problems = Vec::new();
    let mut checked = 0;
    for (name, grants) in declared {
        let path = plugins.join(format!("{name}.wasm"));
        if !path.is_file() {
            if required.contains(name) {
                problems.push(format!("{name}: no {}", path.display()));
            }
            continue;
        }
        let bytes = fs::read(&path).map_err(io_err(path.display().to_string()))?;
        checked += 1;
        match component_reach(&bytes) {
            Ok(actual) if actual == *grants => {}
            Ok(actual) => problems.push(format!(
                "{name}: declares grants {} but its component reaches {}",
                names(grants),
                names(&actual)
            )),
            Err(why) => problems.push(format!("{name}: {why}")),
        }
    }
    if problems.is_empty() {
        Ok(checked)
    } else {
        Err(XtaskError::Modules(problems.join("\n")))
    }
}
