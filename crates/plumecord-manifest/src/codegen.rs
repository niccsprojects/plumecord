use std::fmt::Write;

use crate::error::grants;
use crate::model::{Grant, Module, Toggle};

#[must_use]
pub fn codegen(module: &Module) -> String {
    let toggles: Vec<&Toggle> = module.switches().collect();
    let mut out = String::new();
    toggle_set(&mut out, &toggles);
    host(&mut out, module, &toggles);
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

const HELPERS: &str = "    pub fn say_once(level: crate::sunbird::plugin::log::Level, text: &str) {
        thread_local! {
            static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let new = SAID.with_borrow_mut(|said| {
            let new = !said.iter().any(|known| known == text);
            if new {
                said.push(text.to_owned());
            }
            new
        });
        if new {
            crate::sunbird::plugin::log::write(level, text);
        }
    }

    pub fn hold(
        held: &mut Option<crate::sunbird::plugin::tweaks::Held>,
        wanted: bool,
        tweak: &str,
    ) {
        if !wanted {
            *held = None;
        } else if held.is_none() {
            *held = crate::sunbird::plugin::tweaks::take(tweak)
                .inspect_err(|err| {
                    let text = format!(\"{tweak} is not available: {}\", err.name());
                    say_once(crate::sunbird::plugin::log::Level::Warn, &text);
                })
                .ok();
        }
    }

    pub async fn sleep_until(at: u64) {
        const LONGEST_MS: u64 = 3_600_000;
        loop {
            let left = at.saturating_sub(crate::sunbird::plugin::host::now()).min(LONGEST_MS);
            let Ok(left @ 1..) = u32::try_from(left) else {
                break;
            };
            crate::sunbird::plugin::host::sleep(left).await;
        }
    }
}\n\n";

fn host(out: &mut String, module: &Module, toggles: &[&Toggle]) {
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
    fn switches() -> Vec<crate::sunbird::plugin::settings::Spec> {
        vec![\n",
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
        "        ]
    }

    pub fn define(extra: Vec<crate::sunbird::plugin::settings::Spec>) {
        let mut specs = switches();
        specs.extend(extra);
        crate::sunbird::plugin::settings::define(&specs);
    }

    pub fn define_page(extra: Vec<crate::sunbird::plugin::settings::Field>) {
        let fields: Vec<_> = switches()
            .into_iter()
            .map(|spec| crate::sunbird::plugin::settings::Field {
                key: spec.key,
                title: spec.title,
                description: spec.description,
                kind: crate::sunbird::plugin::settings::FieldKind::Basic(spec.kind),
            })
            .chain(extra)
            .collect();
        crate::sunbird::plugin::settings::define_page(&fields);
    }

    pub fn report(status: &::plumecord_sdk::Status) {
        let _ = crate::sunbird::plugin::storage::set(::plumecord_sdk::STATUS_KEY, &status.to_json());
    }

",
    );
    out.push_str(HELPERS);
    if module
        .component_grants()
        .iter()
        .any(|grant| matches!(grant, Grant::Gateway | Grant::Rewrite))
    {
        out.push_str(
            "#[allow(clippy::derivable_impls, reason = \"the type is generated\")]
impl Default for crate::sunbird::plugin::gateway::Filter {
    fn default() -> Self {
        Self { channel: None, guild: None, author: None }
    }
}\n\n",
        );
    }
}

fn module_macro(out: &mut String, module: &Module, starts: bool) {
    let grants = grants(&module.component_grants());
    let _ = writeln!(
        out,
        "macro_rules! module {{
    ($(tags: $tags:path,)? $(settings: $settings:ident,)? impl $($rest:tt)*) => {{
        #[::sunbird_sdk::plugin($(tags: $tags,)? $(settings: $settings,)? grants: [{grants}], description: {}, version: {}, author: {}, min_sunbird: \"2026.12.19.2012\", enabled: {starts})]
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
