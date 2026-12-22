use std::fmt::Write;

use crate::model::{Backend, Module, Status, Toggle};

#[must_use]
pub fn codegen(module: &Module) -> String {
    let toggles: Vec<&Toggle> = module
        .toggles
        .iter()
        .filter(|toggle| toggle.status == Status::Shipped && toggle.backend == Backend::Module)
        .collect();
    let mut out = String::new();
    toggle_set(&mut out, &toggles);
    host(&mut out, &toggles);
    module_macro(
        &mut out,
        module,
        toggles.iter().any(|toggle| toggle.default),
    );
    out
}

fn toggle_set(out: &mut String, toggles: &[&Toggle]) {
    let ids: Vec<&str> = toggles.iter().map(|toggle| toggle.id.as_str()).collect();

    out.push_str("#[allow(non_camel_case_types)]\n#[derive(Clone, Copy, PartialEq, Eq, Debug)]\n");
    if ids.is_empty() {
        out.push_str("#[allow(clippy::empty_enums)]\npub enum Toggle {}\n\n");
    } else {
        out.push_str("pub enum Toggle {\n");
        for id in &ids {
            let _ = writeln!(out, "    {id},");
        }
        out.push_str("}\n\n");
    }

    let all = ids
        .iter()
        .map(|id| format!("Self::{id}"))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "impl ::plumecord_sdk::ToggleSet for Toggle {{\n    const ALL: &'static [Self] = &[{all}];\n"
    );
    out.push_str("    fn id(self) -> &'static str {\n");
    if ids.is_empty() {
        out.push_str("        match self {}\n");
    } else {
        out.push_str("        match self {\n");
        for id in &ids {
            let _ = writeln!(out, "            Self::{id} => {},", literal(id));
        }
        out.push_str("        }\n");
    }
    out.push_str("    }\n\n    fn default_on(self) -> bool {\n");
    let on = toggles
        .iter()
        .filter(|toggle| toggle.default)
        .map(|toggle| format!("Self::{}", toggle.id))
        .collect::<Vec<_>>();
    if on.is_empty() {
        out.push_str("        false\n");
    } else {
        let _ = writeln!(out, "        matches!(self, {})", on.join(" | "));
    }
    out.push_str("    }\n}\n\n");
}

fn host(out: &mut String, toggles: &[&Toggle]) {
    out.push_str(
        "pub mod host {
    #[must_use]
    pub fn wanted(toggle: super::Toggle) -> bool {
        match crate::sunbird::plugin::settings::get(::plumecord_sdk::ToggleSet::id(toggle)) {
            crate::sunbird::plugin::settings::Value::Switch(on) => on,
            _ => ::plumecord_sdk::ToggleSet::default_on(toggle),
        }
    }

    #[allow(clippy::too_many_lines, reason = \"generated, one entry per toggle\")]
    pub fn define(extra: Vec<crate::sunbird::plugin::settings::Spec>) {
        let mut specs = vec![\n",
    );
    for toggle in toggles {
        let _ = writeln!(
            out,
            "            crate::sunbird::plugin::settings::Spec {{
                key: {}.to_owned(),
                title: {}.to_owned(),
                description: Some({}.to_owned()),
                kind: crate::sunbird::plugin::settings::Kind::Switch(
                    crate::sunbird::plugin::settings::SwitchSpec {{
                        default: {},
                        holds: None,
                    }},
                ),
            }},",
            literal(toggle.id.as_str()),
            literal(&toggle.title),
            literal(&toggle.description),
            toggle.default,
        );
    }
    out.push_str(
        "        ];
        specs.extend(extra);
        crate::sunbird::plugin::settings::define(&specs);
    }

    pub fn report(status: &::plumecord_sdk::Status) {
        let _ = crate::sunbird::plugin::storage::set(::plumecord_sdk::STATUS_KEY, &status.to_json());
    }

    #[must_use]
    pub fn account() -> ::plumecord_sdk::Account {
        ::plumecord_sdk::Account::from(crate::sunbird::plugin::host::current_user())
    }
}\n\n",
    );
}

fn module_macro(out: &mut String, module: &Module, starts: bool) {
    let grants = module
        .component_grants()
        .iter()
        .map(|grant| grant.ident())
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "macro_rules! module {{
    ($(tags: $tags:path,)? $(settings: $settings:ident,)? impl $($rest:tt)*) => {{
        #[::sunbird_sdk::plugin($(tags: $tags,)? $(settings: $settings,)? grants: [{grants}], description: {}, version: {}, author: {}, enabled: {starts})]
        impl $($rest)*
    }};
}}",
        literal(&module.summary),
        literal(&module.version.to_string()),
        literal(&module.authors.join(", ")),
    );
}

fn literal(text: &str) -> String {
    format!("{text:?}")
}

#[cfg(feature = "toml")]
pub fn emit(manifest_path: &str) {
    println!("cargo:rerun-if-changed={manifest_path}");
    let text = std::fs::read_to_string(manifest_path)
        .unwrap_or_else(|err| panic!("{manifest_path}: {err}"));
    let module = crate::parse(&text).unwrap_or_else(|err| panic!("{manifest_path}: {err}"));
    let out = std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR for build scripts");
    let path = std::path::Path::new(&out).join("module.rs");
    std::fs::write(&path, codegen(&module))
        .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}
