use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_manifest::{
    Backend, DESCRIPTION_MAX, EXCLUDED, Grant, Risk, SUMMARY_MAX, Source, Status, Tier, Toggle,
    ToggleId, Upstream, required_risks,
};
use serde::Serialize;
use serde_json::Value;

use crate::reach::implied;
use crate::sunbird::{io_err, root};
use crate::{NewModuleArgs, XtaskError};

const MAP: &str = "crates/xtask/modules.json";
const PLUGINS: &str = "vendor/sunbird/plugins";
const WORKSPACE: &str = "modules/Cargo.toml";
const REGISTRY: &str = "tools/module-harness/tests/modules.rs";
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];
const SHOWS_TO_WRITE: &str = "Say where on screen this shows and when, from the plugin's source";
const HARNESS_PATH: (&str, &str) = ("#[path = \"../../../modules/", "/tests/harness.rs\"]");

const CARGO_TOML: &str = include_str!("../templates/module/Cargo.toml.tpl");
const MODULE_TOML: &str = include_str!("../templates/module/module.toml.tpl");
const BUILD_RS: &str = include_str!("../templates/module/build.rs.tpl");
const LIB_RS: &str = include_str!("../templates/module/lib.rs.tpl");
const HARNESS_RS: &str = include_str!("../templates/module/harness.rs.tpl");
const PAGE_MD: &str = include_str!("../templates/module/page.md.tpl");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub tier: Tier,
    pub grants: BTreeSet<Grant>,
    pub toggles: Vec<Toggle>,
    pub manifest_only: bool,
}

impl Spec {
    #[must_use]
    pub fn new(slug: &str, manifest_only: bool) -> Self {
        let name = words(slug);
        Self {
            slug: slug.to_owned(),
            summary: name.clone(),
            name,
            tier: Tier::P3,
            grants: BTreeSet::new(),
            toggles: if manifest_only {
                Vec::new()
            } else {
                vec![example()]
            },
            manifest_only,
        }
    }
}

fn example() -> Toggle {
    Toggle {
        id: ToggleId("Example".to_owned()),
        title: "Example".to_owned(),
        description: "Keeps F1 from opening Discord's help page".to_owned(),
        shows: "Nothing new on screen. F1 does nothing while this is on.".to_owned(),
        risk: BTreeSet::from([Risk::Cosmetic]),
        default: false,
        paid_unlock: false,
        confirm: None,
        status: Status::Shipped,
        upstream: None,
        backend: Backend::Module,
        vencord: Vec::new(),
        grants: None,
        settings: Vec::new(),
        outside_service: true,
        intercept_only: false,
        import: BTreeMap::new(),
    }
}

fn words(slug: &str) -> String {
    slug.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[must_use]
pub fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

fn crate_ident(slug: &str) -> String {
    slug.replace('-', "_")
}

fn toggle_id(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

fn pascal(plugin: &str) -> String {
    words(plugin).replace(' ', "")
}

fn normalized(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn excluded(name: &str) -> bool {
    EXCLUDED
        .iter()
        .any(|entry| normalized(entry) == normalized(name))
}

fn attribute_from(source: &str) -> &str {
    source
        .find("sunbird_sdk::plugin(")
        .map_or(source, |at| &source[at..])
}

pub fn sunbird_plugin_grants(source: &str) -> Result<BTreeSet<Grant>, String> {
    let attribute = attribute_from(source);
    let Some(list) = attribute
        .find("grants:")
        .map(|at| &attribute[at + "grants:".len()..])
        .and_then(|rest| rest.trim_start().strip_prefix('['))
        .and_then(|rest| rest.split_once(']'))
        .map(|(list, _)| list)
    else {
        return Ok(BTreeSet::new());
    };
    list.split(',')
        .map(str::trim)
        .filter(|ident| !ident.is_empty())
        .map(|ident| {
            serde_json::from_value(Value::String(ident.to_owned()))
                .map_err(|_| format!("unknown grant `{ident}`"))
        })
        .collect()
}

fn brief(text: &str, most: usize) -> String {
    let mut short = String::new();
    for word in text.split_whitespace() {
        if short.chars().count() + 1 + word.chars().count() > most {
            break;
        }
        if !short.is_empty() {
            short.push(' ');
        }
        short.push_str(word);
    }
    short.trim_end_matches(['.', ',', ':', ';']).to_owned()
}

fn sunbird_plugin_description(source: &str) -> String {
    let attribute = attribute_from(source);
    attribute
        .find("description:")
        .map(|at| attribute[at + "description:".len()..].trim_start())
        .and_then(|rest| rest.strip_prefix('"'))
        .and_then(|rest| rest.split_once('"'))
        .map_or_else(String::new, |(text, _)| text.to_owned())
}

fn flag(entry: &Value, key: &str) -> bool {
    !entry[key].is_null() && entry[key] != false
}

#[must_use]
pub fn planned_risk(entry: &Value, grants: &BTreeSet<Grant>) -> BTreeSet<Risk> {
    let mut risk = required_risks(grants, false);
    if flag(entry, "paidUnlock") || flag(entry, "accountRisk") {
        risk.insert(Risk::AccountRisk);
    }
    if flag(entry, "thirdParty") {
        risk.insert(Risk::ThirdParty);
    }
    if risk.is_empty() {
        risk.insert(Risk::Cosmetic);
    }
    risk
}

fn planned(entry: &Value, grants: &BTreeSet<Grant>) -> Option<Toggle> {
    let name = entry["name"].as_str()?;
    let source = if entry["bestVersion"]
        .as_str()
        .is_some_and(|best| best.contains("Equicord"))
    {
        Source::Equicord
    } else {
        Source::Vencord
    };
    Some(Toggle {
        id: ToggleId(toggle_id(name)),
        title: name.to_owned(),
        description: brief(entry["note"].as_str().unwrap_or_default(), DESCRIPTION_MAX),
        shows: String::new(),
        risk: planned_risk(entry, grants),
        default: false,
        paid_unlock: flag(entry, "paidUnlock"),
        confirm: None,
        status: Status::Planned,
        upstream: Some(Upstream {
            source,
            plugin: name.to_owned(),
            authors: Vec::new(),
        }),
        backend: Backend::Module,
        vencord: Vec::new(),
        grants: None,
        settings: Vec::new(),
        outside_service: true,
        intercept_only: false,
        import: BTreeMap::new(),
    })
}

fn shipped(plugin: &str, id: String, plugins: &Path) -> Result<Option<Toggle>, XtaskError> {
    let path = plugins.join(plugin).join("src/lib.rs");
    if !path.is_file() {
        return Ok(None);
    }
    let source = fs::read_to_string(&path).map_err(io_err(path.display().to_string()))?;
    let grants = sunbird_plugin_grants(&source)
        .map(implied)
        .map_err(|why| XtaskError::Modules(format!("{}: {why}", path.display())))?;
    let mut risk = required_risks(&grants, false);
    if risk.is_empty() {
        risk.insert(Risk::Cosmetic);
    }
    Ok(Some(Toggle {
        title: id.clone(),
        id: ToggleId(id),
        description: brief(&sunbird_plugin_description(&source), DESCRIPTION_MAX),
        shows: SHOWS_TO_WRITE.to_owned(),
        risk,
        default: false,
        paid_unlock: false,
        confirm: None,
        status: Status::Shipped,
        upstream: None,
        backend: Backend::SunbirdPlugin {
            name: plugin.to_owned(),
            grants,
        },
        vencord: Vec::new(),
        grants: None,
        settings: Vec::new(),
        outside_service: true,
        intercept_only: false,
        import: BTreeMap::new(),
    }))
}

pub fn prefill(spec: &mut Spec, map: &Value, plugins: &Path) -> Result<bool, XtaskError> {
    let Some(module) = map["modules"].as_array().and_then(|modules| {
        modules.iter().find(|module| {
            module["module"]
                .as_str()
                .is_some_and(|name| slug(name) == spec.slug)
        })
    }) else {
        return Ok(false);
    };
    if let Some(name) = module["module"].as_str() {
        name.clone_into(&mut spec.name);
    }
    if let Some(summary) = module["summary"].as_str() {
        spec.summary = brief(summary, SUMMARY_MAX);
    }
    if let Ok(tier) = serde_json::from_value(module["moduleTier"].clone()) {
        spec.tier = tier;
    }
    let folded: Vec<&str> = module["sunbirdPluginsFoldedIn"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut toggles = Vec::new();
    for &plugin in &folded {
        let listed = map["sunbirdUpgrades"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|upgrade| upgrade["sunbirdPlugin"] == plugin)
            .and_then(|upgrade| upgrade["vencordName"].as_str());
        let id = listed.map_or_else(|| pascal(plugin), toggle_id);
        toggles.extend(shipped(plugin, id, plugins)?);
    }
    toggles.extend(
        module["plugins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| {
                !entry["sunbirdDuplicate"]
                    .as_str()
                    .is_some_and(|plugin| folded.contains(&plugin))
            })
            .filter_map(|entry| planned(entry, &spec.grants)),
    );
    for toggle in toggles {
        let names = [
            Some(toggle.id.as_str()),
            toggle.upstream.as_ref().map(|up| up.plugin.as_str()),
        ];
        let taken = spec.toggles.iter().any(|seen| seen.id == toggle.id);
        if !taken && !names.into_iter().flatten().any(excluded) {
            spec.toggles.push(toggle);
        }
    }
    Ok(true)
}

fn quoted(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("plain values always serialize")
}

fn toggle_toml(toggle: &Toggle) -> String {
    let mut lines = vec![
        "\n[[toggle]]".to_owned(),
        format!("id = {}", quoted(&toggle.id)),
        format!("title = {}", quoted(&toggle.title)),
        format!("description = {}", quoted(&toggle.description)),
        format!("shows = {}", quoted(&toggle.shows)),
        format!("risk = {}", quoted(&toggle.risk)),
        format!("default = {}", toggle.default),
    ];
    if toggle.paid_unlock {
        lines.push("paid-unlock = true".to_owned());
    }
    lines.push(format!("status = {}", quoted(&toggle.status)));
    if let Some(upstream) = &toggle.upstream {
        lines.push(format!(
            "upstream = {{ source = {}, plugin = {} }}",
            quoted(&upstream.source),
            quoted(&upstream.plugin)
        ));
    }
    if let Backend::SunbirdPlugin { name, grants } = &toggle.backend {
        lines.push(format!(
            "backend = {{ sunbird-plugin = {{ name = {}, grants = {} }} }}",
            quoted(name),
            quoted(grants)
        ));
    }
    lines.join("\n") + "\n"
}

fn render(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(template.to_owned(), |text, (key, value)| {
            text.replace(&format!("{{{{{key}}}}}"), value)
        })
}

#[must_use]
pub fn scaffold(spec: &Spec) -> Vec<(PathBuf, String)> {
    let dir = Path::new("modules").join(&spec.slug);
    let tier = quoted(&spec.tier);
    let toggles: String = spec.toggles.iter().map(toggle_toml).collect();
    let manifest = render(
        MODULE_TOML,
        &[
            ("slug", &spec.slug),
            ("name", &quoted(&spec.name)),
            ("summary", &quoted(&spec.summary)),
            ("tier", &tier),
            ("grants", &quoted(&spec.grants)),
            ("toggles", &toggles),
        ],
    );
    let mut files = vec![(dir.join("module.toml"), manifest)];
    if spec.manifest_only {
        return files;
    }
    let crate_name = crate_ident(&spec.slug);
    let values = [
        ("slug", spec.slug.as_str()),
        ("name", spec.name.as_str()),
        ("crate", crate_name.as_str()),
    ];
    files.extend([
        (dir.join("Cargo.toml"), render(CARGO_TOML, &values)),
        (dir.join("build.rs"), render(BUILD_RS, &values)),
        (dir.join("src/lib.rs"), render(LIB_RS, &values)),
        (dir.join("tests/harness.rs"), render(HARNESS_RS, &values)),
        (
            Path::new("docs/modules").join(format!("{}.md", spec.slug)),
            render(PAGE_MD, &values),
        ),
    ]);
    files
}

fn members(workspace_toml: &str) -> Option<(usize, usize, BTreeSet<String>)> {
    let start = workspace_toml.find("members = [")?;
    let end = start + workspace_toml[start..].find(']')? + 1;
    let list = &workspace_toml[start + "members = [".len()..end - 1];
    let names = list
        .split(',')
        .map(|item| item.trim().trim_matches('"'))
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect();
    Some((start, end, names))
}

#[must_use]
pub fn register(workspace_toml: &str, tests_rs: &str, slug: &str) -> (String, String) {
    let workspace = members(workspace_toml).map_or_else(
        || workspace_toml.to_owned(),
        |(start, end, mut names)| {
            names.insert(slug.to_owned());
            let list = names.iter().fold(String::new(), |mut list, name| {
                let _ = writeln!(list, "    \"{name}\",");
                list
            });
            format!(
                "{}members = [\n{list}]{}",
                &workspace_toml[..start],
                &workspace_toml[end..]
            )
        },
    );
    let (prefix, suffix) = HARNESS_PATH;
    let mut slugs: BTreeSet<&str> = tests_rs
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix)?.strip_suffix(suffix))
        .collect();
    slugs.insert(slug);
    let tests = slugs.iter().fold(String::new(), |mut tests, slug| {
        let _ = writeln!(tests, "{prefix}{slug}{suffix}\nmod {};", crate_ident(slug));
        tests
    });
    (workspace, tests)
}

fn read(path: &Path) -> Result<String, XtaskError> {
    fs::read_to_string(path).map_err(io_err(path.display().to_string()))
}

fn write(path: &Path, text: &str) -> Result<(), XtaskError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_err(parent.display().to_string()))?;
    }
    fs::write(path, text).map_err(io_err(path.display().to_string()))
}

fn check_slug(slug: &str) -> Result<(), XtaskError> {
    let refuse = |why: String| Err(XtaskError::Modules(why));
    if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
        return refuse(format!(
            "module slug `{slug}` must start with a lowercase letter"
        ));
    }
    if KEYWORDS.contains(&crate_ident(slug).as_str()) {
        return refuse(format!(
            "module slug `{slug}` is a Rust keyword, so it cannot name the harness module"
        ));
    }
    Ok(())
}

fn write_all(
    root: &Path,
    slug: &str,
    files: &[(PathBuf, String)],
    registered: bool,
) -> Result<Vec<PathBuf>, XtaskError> {
    let registry = if registered {
        let (workspace, tests) = (root.join(WORKSPACE), root.join(REGISTRY));
        let (new_workspace, new_tests) = register(&read(&workspace)?, &read(&tests)?, slug);
        Some([(workspace, new_workspace), (tests, new_tests)])
    } else {
        None
    };
    let mut written = Vec::new();
    for (path, text) in files {
        write(&root.join(path), text)?;
        written.push(path.clone());
    }
    for (path, text) in registry.into_iter().flatten() {
        write(&path, &text)?;
        written.push(path);
    }
    Ok(written)
}

pub fn create(root: &Path, spec: &Spec) -> Result<Vec<PathBuf>, XtaskError> {
    check_slug(&spec.slug)?;
    let dir = root.join("modules").join(&spec.slug);
    if dir.exists() {
        return Err(XtaskError::Modules(format!(
            "{} already exists",
            dir.display()
        )));
    }
    let files = scaffold(spec);
    if let Err(err) = plumecord_manifest::parse(&files[0].1) {
        return Err(XtaskError::Modules(format!(
            "the generated module.toml is invalid: {err}"
        )));
    }
    write_all(root, &spec.slug, &files, !spec.manifest_only)
}

pub fn adopt(root: &Path, slug: &str) -> Result<Vec<PathBuf>, XtaskError> {
    check_slug(slug)?;
    let dir = root.join("modules").join(slug);
    let manifest = dir.join("module.toml");
    if !manifest.is_file() {
        return Err(XtaskError::Modules(format!(
            "{} is missing, so there is no module to adopt",
            manifest.display()
        )));
    }
    let module = plumecord_manifest::parse(&read(&manifest)?)
        .map_err(|err| XtaskError::Modules(format!("{}: {err}", manifest.display())))?;
    if module.id.as_str() != slug {
        return Err(XtaskError::Modules(format!(
            "{}: module id `{}` differs from its directory",
            manifest.display(),
            module.id
        )));
    }
    if dir.join("Cargo.toml").exists() {
        return Err(XtaskError::Modules(format!(
            "{} already holds a crate",
            dir.display()
        )));
    }
    let mut spec = Spec::new(slug, false);
    spec.name = module.name;
    let files: Vec<(PathBuf, String)> = scaffold(&spec)
        .into_iter()
        .filter(|(path, _)| !path.ends_with("module.toml"))
        .collect();
    write_all(root, slug, &files, true)
}

pub fn spec(root: &Path, args: &NewModuleArgs) -> Result<Spec, XtaskError> {
    let mut spec = Spec::new(&args.slug, args.manifest_only);
    let map_path = root.join(MAP);
    let map: Value = serde_json::from_str(&read(&map_path)?)?;
    let prefilled = prefill(&mut spec, &map, &root.join(PLUGINS))?;
    if let Some(name) = &args.name {
        name.clone_into(&mut spec.name);
        if !prefilled {
            name.clone_into(&mut spec.summary);
        }
    }
    Ok(spec)
}

pub fn run(args: &NewModuleArgs) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let written = if args.adopt {
        adopt(&root, &args.slug)?
    } else {
        create(&root, &spec(&root, args)?)?
    };
    for path in written {
        println!("wrote {}", path.display());
    }
    Ok(())
}
