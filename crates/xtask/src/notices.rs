use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::XtaskError;
use crate::dist::TARGET;
use crate::sunbird::{DENY, io_err};

pub const THIRD_PARTY: &str = "THIRD-PARTY.txt";
pub const DATA: [&str; 3] = [
    "crates/plumecord-themes/src/code/NOTICE",
    "crates/plumecord-vencord/NOTICE",
    "modules/privacy-shield/src/clearurls/NOTICE",
];
const WASM: &str = "wasm32-unknown-unknown";
const BINARY_CRATES: [&str; 2] = ["phoenix-inject", "phoenix-loader"];
const OWN: [&str; 2] = ["EUPL-1.2", "GPL-3.0-or-later"];
const TEXT_NAMES: [&str; 5] = ["license", "licence", "copying", "notice", "copyright"];
const HOLDERS: &str = "Copyright (c) <year> <copyright holders>";
const EXCEPTION: &str = " WITH LLVM-exception";
const DOCS: &str = "share/doc/rust";
const LIBRARY: &str = "COPYRIGHT-library.html";
const LIBRARY_SOURCE: &str = "lib/rustlib/src/rust/library";
const RULE: &str =
    "--------------------------------------------------------------------------------";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub license: Option<String>,
    pub authors: Vec<String>,
    pub repository: Option<String>,
    pub dir: PathBuf,
    pub git: bool,
}

impl Package {
    fn label(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Listed>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    source: Option<String>,
    authors: Vec<String>,
    repository: Option<String>,
    manifest_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    pkg: String,
    dep_kinds: Vec<DepKind>,
}

#[derive(Deserialize)]
struct DepKind {
    kind: Option<String>,
}

fn refuse(why: impl Into<String>) -> XtaskError {
    XtaskError::Notices(why.into())
}

pub fn shipped(metadata: &[u8], roots: &BTreeSet<String>) -> Result<Vec<Package>, XtaskError> {
    let metadata: Metadata = serde_json::from_slice(metadata)?;
    let packages: BTreeMap<&str, &Listed> = metadata
        .packages
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect();
    let nodes: BTreeMap<&str, &Node> = metadata
        .resolve
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut left = Vec::new();
    for root in roots {
        let id = metadata
            .packages
            .iter()
            .find(|package| package.source.is_none() && package.name == *root)
            .map(|package| package.id.as_str())
            .ok_or_else(|| refuse(format!("the dependency graph has no crate {root}")))?;
        left.push(id);
    }
    let mut seen = BTreeSet::new();
    while let Some(id) = left.pop() {
        if !seen.insert(id) {
            continue;
        }
        let node = nodes
            .get(id)
            .ok_or_else(|| refuse(format!("the dependency graph does not resolve {id}")))?;
        left.extend(
            node.deps
                .iter()
                .filter(|dep| dep.dep_kinds.iter().any(|kind| kind.kind.is_none()))
                .map(|dep| dep.pkg.as_str()),
        );
    }
    Ok(seen
        .iter()
        .filter_map(|id| packages.get(id))
        .filter(|package| {
            package.source.is_some()
                || package
                    .license
                    .as_deref()
                    .is_some_and(|license| !OWN.contains(&license))
        })
        .map(|package| Package {
            name: package.name.clone(),
            version: package.version.clone(),
            license: package.license.clone(),
            authors: package.authors.clone(),
            repository: package.repository.clone(),
            dir: package
                .manifest_path
                .parent()
                .map_or_default(Path::to_path_buf),
            git: package
                .source
                .as_deref()
                .is_some_and(|source| source.starts_with("git+")),
        })
        .collect())
}

pub(crate) fn metadata(dir: &Path, args: &[&str]) -> Result<Vec<u8>, XtaskError> {
    let output = Command::new("cargo")
        .current_dir(dir)
        .args(["metadata", "--format-version", "1"])
        .args(args)
        .output()
        .map_err(io_err("cargo metadata"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(XtaskError::Build(format!(
            "cargo metadata failed in {}\n{}",
            dir.display(),
            String::from_utf8_lossy(&output.stderr)
        )))
    }
}

struct Malformed;

type Choice = Result<Option<Vec<String>>, Malformed>;
type Tokens<'a> = std::iter::Peekable<std::str::SplitWhitespace<'a>>;

fn any_of(tokens: &mut Tokens<'_>, known: &BTreeSet<String>) -> Choice {
    let mut found = all_of(tokens, known)?;
    while tokens.next_if_eq(&"OR").is_some() {
        let next = all_of(tokens, known)?;
        found = found.or(next);
    }
    Ok(found)
}

fn all_of(tokens: &mut Tokens<'_>, known: &BTreeSet<String>) -> Choice {
    let mut found = one_of(tokens, known)?;
    while tokens.next_if_eq(&"AND").is_some() {
        let next = one_of(tokens, known)?;
        found = found.zip(next).map(|(mut found, next)| {
            found.extend(next);
            found
        });
    }
    Ok(found)
}

fn one_of(tokens: &mut Tokens<'_>, known: &BTreeSet<String>) -> Choice {
    match tokens.next().ok_or(Malformed)? {
        "(" => {
            let found = any_of(tokens, known)?;
            if tokens.next() == Some(")") {
                Ok(found)
            } else {
                Err(Malformed)
            }
        }
        ")" | "OR" | "AND" | "WITH" => Err(Malformed),
        id => {
            let id = if tokens.next_if_eq(&"WITH").is_some() {
                format!("{id} WITH {}", tokens.next().ok_or(Malformed)?)
            } else {
                id.to_owned()
            };
            Ok(known.contains(&id).then(|| vec![id]))
        }
    }
}

fn choose(expression: &str, known: &BTreeSet<String>) -> Option<Vec<String>> {
    let spaced = expression
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let mut tokens = spaced.split_whitespace().peekable();
    let found = any_of(&mut tokens, known).ok()?;
    tokens.next().is_none().then_some(found).flatten()
}

pub fn chosen(package: &Package, known: &BTreeSet<String>) -> Result<Vec<String>, XtaskError> {
    let Some(license) = &package.license else {
        return Err(refuse(format!("{} names no licence", package.label())));
    };
    choose(license, known).ok_or_else(|| {
        refuse(format!(
            "{} is under `{license}`, which {DENY} does not allow",
            package.label()
        ))
    })
}

pub fn allowed(deny: &str) -> Result<BTreeSet<String>, XtaskError> {
    let listed = deny
        .split_once("\nallow = [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| list)
        .ok_or_else(|| refuse(format!("{DENY} lists no allowed licences")))?;
    Ok(listed
        .split(',')
        .map(|id| id.trim().trim_matches('"').to_owned())
        .filter(|id| !id.is_empty())
        .collect())
}

fn is_text(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let code = Path::new(&name).extension().is_some_and(|ext| {
        ["rs", "c", "h", "html", "py", "toml"]
            .iter()
            .any(|code| ext == *code)
    });
    !code && (name == "unlicense" || TEXT_NAMES.iter().any(|start| name.starts_with(start)))
}

fn texts_in(dir: &Path, deep: bool, found: &mut Vec<PathBuf>) -> Result<(), XtaskError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(io_err(dir.display().to_string()))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if deep {
                texts_in(&path, deep, found)?;
            }
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_text)
        {
            found.push(path);
        }
    }
    Ok(())
}

fn tidy(text: &str) -> String {
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim_end)
        .collect();
    lines.join("\n").trim_matches('\n').to_owned()
}

fn read_text(path: &Path) -> Result<String, XtaskError> {
    let bytes = fs::read(path).map_err(io_err(path.display().to_string()))?;
    Ok(tidy(&String::from_utf8_lossy(&bytes)))
}

fn holders(package: &Package) -> String {
    let source = fs::read_to_string(package.dir.join("src/lib.rs")).unwrap_or_default();
    let named: Vec<String> = source
        .lines()
        .take(20)
        .filter_map(|line| line.trim_start().strip_prefix("//"))
        .map(|line| line.trim_start_matches(['/', '!']).trim())
        .filter(|line| line.starts_with("Copyright"))
        .map(str::to_owned)
        .collect();
    if !named.is_empty() {
        return named.join("\n");
    }
    let authors: Vec<&str> = package
        .authors
        .iter()
        .map(|author| author.split('<').next().unwrap_or_default().trim())
        .filter(|author| !author.is_empty())
        .collect();
    if authors.is_empty() {
        format!("Copyright (c) the {} contributors", package.name)
    } else {
        format!("Copyright (c) {}", authors.join(", "))
    }
}

fn standard(id: &str, package: &Package, toolchain: &Path) -> Result<Vec<String>, XtaskError> {
    let read = |name: &str| {
        read_text(&toolchain.join("licenses").join(format!("{name}.txt"))).map_err(|err| {
            refuse(format!(
                "{} ships no licence text and there is no standard text for {id}: {err}",
                package.label()
            ))
        })
    };
    if let Some(id) = id.strip_suffix(EXCEPTION) {
        return Ok(vec![read(id)?, read("LLVM-exception")?]);
    }
    let text = read(id)?;
    if id != "MIT" {
        return if text.contains("<year>") {
            Err(refuse(format!(
                "{} ships no licence text and {id} needs its copyright line",
                package.label()
            )))
        } else {
            Ok(vec![text])
        };
    }
    if text.contains(HOLDERS) {
        Ok(vec![text.replace(HOLDERS, &holders(package))])
    } else {
        Err(refuse(
            "the toolchain's MIT text has no place for the copyright line",
        ))
    }
}

pub fn texts(
    package: &Package,
    known: &BTreeSet<String>,
    toolchain: &Path,
) -> Result<Vec<String>, XtaskError> {
    let ids = chosen(package, known)?;
    let mut top = Vec::new();
    texts_in(&package.dir, false, &mut top)?;
    if package.git {
        let mut dir = package.dir.as_path();
        while !dir.join(".git").exists() {
            dir = dir
                .parent()
                .ok_or_else(|| refuse(format!("{} is not in a git checkout", package.label())))?;
            texts_in(dir, false, &mut top)?;
        }
    }
    let mut found = if top.is_empty() {
        let mut found = Vec::new();
        for id in &ids {
            found.extend(standard(id, package, toolchain)?);
        }
        found
    } else {
        Vec::new()
    };
    let mut files = Vec::new();
    texts_in(&package.dir, true, &mut files)?;
    files.extend(
        top.into_iter()
            .filter(|path| !path.starts_with(&package.dir)),
    );
    for path in files {
        found.push(read_text(&path)?);
    }
    found.retain(|text| !text.is_empty());
    if found.is_empty() {
        return Err(refuse(format!(
            "{} has empty licence files",
            package.label()
        )));
    }
    Ok(found)
}

fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&#60;", "<")
        .replace("&#62;", ">")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#38;", "&")
        .replace("&amp;", "&")
}

pub type Component = (String, String, Vec<String>);

fn folders(dir: &Path) -> Result<Vec<String>, XtaskError> {
    Ok(fs::read_dir(dir)
        .map_err(io_err(dir.display().to_string()))?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect())
}

fn quoted(manifest: &str, key: &str) -> Option<String> {
    manifest
        .lines()
        .find_map(|line| line.strip_prefix(key)?.trim().strip_prefix('='))
        .map(|value| value.trim().trim_matches('"').to_owned())
}

pub fn library(
    sysroot: &Path,
    linked: &BTreeSet<String>,
    known: &BTreeSet<String>,
) -> Result<Vec<Component>, XtaskError> {
    let docs = sysroot.join(DOCS);
    let html = docs.join(LIBRARY);
    let html = fs::read_to_string(&html).map_err(io_err(html.display().to_string()))?;
    let own = html
        .split_once("<body>")
        .and_then(|(_, rest)| rest.split_once("<h2 id=\"out-of-tree-dependencies\">"))
        .map(|(own, _)| plain(own))
        .ok_or_else(|| refuse(format!("{LIBRARY} of the Rust toolchain has a new layout")))?;
    let own: Vec<&str> = own
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let own = own.join("\n");
    let mut texts = vec![own.clone()];
    for id in ["Apache-2.0", "MIT", "LLVM-exception", "Unicode-3.0"] {
        if own.contains(id) {
            let text = read_text(&docs.join("licenses").join(format!("{id}.txt")))?;
            texts.push(text.replace(HOLDERS, "Copyright (c) The Rust Project Developers"));
        }
    }
    let mut found = vec![(
        "Rust standard library".to_owned(),
        "MIT OR Apache-2.0".to_owned(),
        texts,
    )];
    let source = sysroot.join(LIBRARY_SOURCE);
    let vendor = source.join("vendor");
    let (parts, vendored) = (folders(&source)?, folders(&vendor)?);
    for name in linked {
        let mut copies: Vec<&String> = vendored
            .iter()
            .filter(|folder| {
                folder.match_indices('-').any(|(at, _)| {
                    folder[..at].replace('-', "_") == *name
                        && folder[at + 1..].starts_with(|c: char| c.is_ascii_digit())
                })
            })
            .collect();
        copies.sort();
        if copies.is_empty() && !parts.iter().any(|part| part.replace('-', "_") == *name) {
            return Err(refuse(format!(
                "the Rust standard library links {name}, but {} has no source of it",
                source.display()
            )));
        }
        for folder in copies {
            let dir = vendor.join(folder);
            let manifest = dir.join("Cargo.toml");
            let manifest =
                fs::read_to_string(&manifest).map_err(io_err(manifest.display().to_string()))?;
            let package = Package {
                name: quoted(&manifest, "name").unwrap_or_else(|| folder.clone()),
                version: quoted(&manifest, "version").unwrap_or_default(),
                license: quoted(&manifest, "license"),
                authors: Vec::new(),
                repository: None,
                dir,
                git: false,
            };
            found.push((
                format!("{} (in the Rust standard library)", package.label()),
                package.license.clone().unwrap_or_default(),
                self::texts(&package, known, &docs)?,
            ));
        }
    }
    Ok(found)
}

pub fn data(notices: &str) -> Result<Vec<Component>, XtaskError> {
    let marks = format!("{RULE}\n");
    notices
        .replace("\r\n", "\n")
        .split(&marks)
        .filter(|block| !block.trim().is_empty())
        .map(|block| {
            let (head, text) = block.split_once("\n\n").unwrap_or((block, ""));
            let text = tidy(text);
            match head.split_once(" | ") {
                Some((name, license)) if !text.is_empty() => {
                    Ok((name.to_owned(), license.to_owned(), vec![text]))
                }
                _ => Err(refuse(format!(
                    "a notice without licence or text: {name}",
                    name = head.trim()
                ))),
            }
        })
        .collect()
}

#[must_use]
pub fn render(components: &[Component]) -> String {
    let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut order: Vec<&str> = Vec::new();
    let mut out = String::from(
        "Plumecord contains the components below. Each line names a component, its licence and the numbers of its notices, which follow after the list.\n\n",
    );
    for (name, license, texts) in components {
        let refs: BTreeSet<usize> = texts
            .iter()
            .map(|text| {
                *numbers.entry(text).or_insert_with(|| {
                    order.push(text);
                    order.len()
                })
            })
            .collect();
        let refs: Vec<String> = refs.iter().map(usize::to_string).collect();
        let _ = writeln!(out, "{name}, {license} [{}]", refs.join(", "));
    }
    for (index, text) in order.iter().enumerate() {
        let _ = write!(out, "\n{RULE}\nNotice {}\n{RULE}\n\n{text}\n", index + 1);
    }
    out.replace('\n', "\r\n")
}

fn toolchain(tree: &Path) -> Result<PathBuf, XtaskError> {
    let output = Command::new("rustc")
        .current_dir(tree)
        .args(["--print", "sysroot"])
        .output()
        .map_err(io_err("rustc --print sysroot"))?;
    if output.status.success() {
        Ok(PathBuf::from(
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        ))
    } else {
        Err(refuse("rustc does not say where its toolchain is"))
    }
}

fn linked(sysroot: &Path) -> Result<BTreeSet<String>, XtaskError> {
    let mut found = BTreeSet::new();
    for target in [TARGET, WASM] {
        let dir = sysroot.join("lib/rustlib").join(target).join("lib");
        let listing = fs::read_dir(&dir).map_err(io_err(dir.display().to_string()))?;
        found.extend(listing.flatten().filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let name = name.strip_suffix(".rlib")?.strip_prefix("lib")?;
            name.rsplit_once('-').map(|(name, _)| name.to_owned())
        }));
    }
    Ok(found)
}

pub fn third_party(
    root: &Path,
    tree: &Path,
    plugins: &BTreeSet<String>,
    modules: &BTreeSet<String>,
) -> Result<String, XtaskError> {
    let binaries = BINARY_CRATES.map(str::to_owned).into();
    let mut packages = BTreeSet::new();
    for (dir, platform, roots) in [
        (tree.to_path_buf(), TARGET, &binaries),
        (tree.join("plugins"), WASM, plugins),
        (root.join("modules"), WASM, modules),
    ] {
        let found = metadata(&dir, &["--locked", "--filter-platform", platform])?;
        packages.extend(shipped(&found, roots)?);
    }
    let deny = root.join(DENY);
    let known = allowed(&fs::read_to_string(&deny).map_err(io_err(deny.display().to_string()))?)?;
    let sysroot = toolchain(tree)?;
    let docs = sysroot.join(DOCS);
    let mut components = Vec::new();
    let mut problems = Vec::new();
    for package in &packages {
        match texts(package, &known, &docs) {
            Ok(texts) => components.push((
                package.repository.as_ref().map_or_else(
                    || package.label(),
                    |repository| format!("{} ({repository})", package.label()),
                ),
                package.license.clone().unwrap_or_default(),
                texts,
            )),
            Err(err) => problems.push(err.to_string()),
        }
    }
    if !problems.is_empty() {
        return Err(refuse(problems.join("\n")));
    }
    components.extend(library(&sysroot, &linked(&sysroot)?, &known)?);
    for file in DATA {
        let notices = root.join(file);
        components.extend(data(
            &fs::read_to_string(&notices).map_err(io_err(notices.display().to_string()))?,
        )?);
    }
    println!(
        "{THIRD_PARTY} covers {} crates and the Rust standard library",
        packages.len()
    );
    Ok(render(&components))
}
