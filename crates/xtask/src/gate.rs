use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::dist::{TARGET, clean_commit, exec, run};
use crate::notices::metadata;
use crate::patched::{CHECK_ARGS, PACKAGES, deny_in};
use crate::sunbird::{git, io_err, root, touches, with_patched_at};
use crate::{GateArgs, XtaskError, audit, commits, module, patched, sunbird};

const HARNESS_CRATES: [&str; 3] = ["plugin-harness", "stand-in", "plugin-pack"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub dir: String,
    pub deps: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Context {
    pub crates: Vec<Member>,
    pub sunbird: Vec<Member>,
    pub modules: Vec<Member>,
    pub module_deps: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Commits,
    Fmt,
    Machete,
    Deny,
    Clippy(Option<Vec<String>>),
    Test(Option<Vec<String>>),
    ModuleClippy(Option<Vec<String>>),
    ModuleCheck,
    SunbirdCheck,
    SunbirdAudit,
    SunbirdTest,
    SunbirdCrates {
        deny: bool,
        test: Vec<String>,
        harness: bool,
    },
    Linux(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub kind: Kind,
    pub why: String,
}

fn scope(names: Option<&Vec<String>>) -> String {
    names.map_or_else(|| "all".to_owned(), |names| names.join(" "))
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Commits => write!(f, "commits"),
            Self::Fmt => write!(f, "fmt"),
            Self::Machete => write!(f, "machete"),
            Self::Deny => write!(f, "deny"),
            Self::Clippy(names) => write!(f, "clippy {}", scope(names.as_ref())),
            Self::Test(names) => write!(f, "test {}", scope(names.as_ref())),
            Self::ModuleClippy(names) => write!(f, "module clippy {}", scope(names.as_ref())),
            Self::ModuleCheck => write!(f, "module check"),
            Self::SunbirdCheck => write!(f, "sunbird check"),
            Self::SunbirdAudit => write!(f, "sunbird audit"),
            Self::SunbirdTest => write!(f, "sunbird test with release binaries"),
            Self::SunbirdCrates {
                deny,
                test,
                harness,
            } => {
                let mut parts = Vec::new();
                if *deny {
                    parts.push("deny".to_owned());
                }
                if !test.is_empty() {
                    parts.push(format!("test {}", test.join(" ")));
                }
                if *harness {
                    parts.push("check plugin-harness".to_owned());
                }
                write!(f, "sunbird {}", parts.join(", "))
            }
            Self::Linux(None) => write!(f, "linux check, all steps"),
            Self::Linux(Some(steps)) => write!(f, "linux check: {steps}"),
        }
    }
}

#[must_use]
pub fn dependents(members: &[Member], seeds: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = seeds.clone();
    loop {
        let before = found.len();
        for member in members {
            if member.deps.iter().any(|dep| found.contains(dep)) {
                found.insert(member.name.clone());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

fn why(paths: &[String]) -> String {
    match paths {
        [] => String::new(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} and {} more", rest.len()),
    }
}

fn names_in(members: &[Member], dirs: &BTreeSet<String>) -> BTreeSet<String> {
    members
        .iter()
        .filter(|member| dirs.contains(&member.dir))
        .map(|member| member.name.clone())
        .collect()
}

fn full_plan(steps: &mut Vec<Step>, why: &str) {
    for kind in [
        Kind::Deny,
        Kind::Clippy(None),
        Kind::Test(None),
        Kind::ModuleCheck,
        Kind::SunbirdCheck,
        Kind::SunbirdAudit,
        Kind::SunbirdTest,
        Kind::Linux(None),
    ] {
        steps.push(Step {
            kind,
            why: why.to_owned(),
        });
    }
}

#[derive(Default)]
struct Seen {
    paths: BTreeMap<&'static str, Vec<String>>,
    crates: BTreeSet<String>,
    modules: BTreeSet<String>,
    sunbird: BTreeSet<String>,
    plugins: BTreeSet<String>,
    sunbird_lock: bool,
    plugins_lock: bool,
}

impl Seen {
    fn note(&mut self, category: &'static str, path: &str) {
        self.paths
            .entry(category)
            .or_default()
            .push(path.to_owned());
    }

    fn why(&self, categories: &[&str]) -> String {
        let paths: Vec<String> = categories
            .iter()
            .filter_map(|category| self.paths.get(category))
            .flatten()
            .cloned()
            .collect();
        why(&paths)
    }

    fn has(&self, category: &str) -> bool {
        self.paths.contains_key(category)
    }

    fn sunbird_path(&mut self, path: &str) {
        match path.split('/').collect::<Vec<_>>().as_slice() {
            ["Cargo.lock" | "Cargo.toml"] => self.sunbird_lock = true,
            ["plugins", "Cargo.lock" | "Cargo.toml"] => self.plugins_lock = true,
            ["crates", dir, _, ..] => {
                self.sunbird.insert(format!("crates/{dir}"));
            }
            ["plugins", plugin, _, ..] => {
                self.plugins.insert((*plugin).to_owned());
            }
            _ => {}
        }
    }

    fn path(&mut self, path: &str, touched: &BTreeMap<String, Vec<String>>, cx: &Context) {
        let parts: Vec<&str> = path.split('/').collect();
        let category = match parts.as_slice() {
            _ if Path::new(path).extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("txt")
            }) =>
            {
                "other"
            }
            ["vendor", "sunbird.pin" | "sunbird"] | ["rust-toolchain.toml"] => "full",
            ["Cargo.toml" | "Cargo.lock"] | [".cargo", ..] => "workspace",
            ["deny.toml"] => "deny",
            ["crates", krate, rest @ ..] => {
                let dir = format!("crates/{krate}");
                if let Some(member) = cx.crates.iter().find(|member| member.dir == dir) {
                    self.crates.insert(member.name.clone());
                }
                if rest == ["Cargo.toml"] {
                    self.note("deny", path);
                }
                "crates"
            }
            ["modules", "Cargo.toml" | "Cargo.lock"] => "modules-all",
            ["modules", module, _, ..] => {
                self.modules.insert((*module).to_owned());
                "modules"
            }
            ["tools", "module-harness", ..] => "harness",
            ["tools", "linux-check", ..] => "linux",
            ["patches", "sunbird", "deny.toml"] => "sunbird-deny",
            ["patches", "sunbird", file]
                if Path::new(file)
                    .extension()
                    .is_some_and(|ext| ext == "patch") =>
            {
                for inner in touched.get(path).into_iter().flatten() {
                    self.sunbird_path(inner);
                }
                "patches"
            }
            _ => "other",
        };
        self.note(category, path);
    }
}

#[must_use]
pub fn plan(
    changed: &[String],
    touched: &BTreeMap<String, Vec<String>>,
    cx: &Context,
    full: bool,
) -> Vec<Step> {
    let step = |kind, why: String| Step { kind, why };
    let mut steps = vec![
        step(Kind::Commits, "always".to_owned()),
        step(Kind::Fmt, "always".to_owned()),
        step(Kind::Machete, "always".to_owned()),
    ];
    if full {
        full_plan(&mut steps, "--full");
        return steps;
    }
    let mut seen = Seen::default();
    for path in changed {
        seen.path(path, touched, cx);
    }
    if seen.has("full") {
        full_plan(&mut steps, &seen.why(&["full"]));
        return steps;
    }
    if seen.has("workspace") || seen.has("deny") {
        steps.push(step(Kind::Deny, seen.why(&["workspace", "deny"])));
    }
    let affected = dependents(&cx.crates, &seen.crates);
    if seen.has("workspace") {
        let why = seen.why(&["workspace"]);
        steps.push(step(Kind::Clippy(None), why.clone()));
        steps.push(step(Kind::Test(None), why));
    } else if !affected.is_empty() {
        let names: Vec<String> = affected.iter().cloned().collect();
        let why = seen.why(&["crates"]);
        steps.push(step(Kind::Clippy(Some(names.clone())), why.clone()));
        steps.push(step(Kind::Test(Some(names)), why));
    }
    let modules_all =
        seen.has("modules-all") || affected.iter().any(|name| cx.module_deps.contains(name));
    let module_dirs: BTreeSet<String> = cx.modules.iter().map(|m| m.dir.clone()).collect();
    let built: BTreeSet<String> = seen.modules.intersection(&module_dirs).cloned().collect();
    let modules_why = seen.why(&["modules-all", "modules", "crates"]);
    if modules_all {
        steps.push(step(Kind::ModuleClippy(None), modules_why));
    } else if !built.is_empty() {
        let names = names_in(&cx.modules, &built).into_iter().collect();
        steps.push(step(Kind::ModuleClippy(Some(names)), modules_why));
    }
    if modules_all || seen.has("modules") || seen.has("patches") {
        steps.push(step(
            Kind::ModuleCheck,
            seen.why(&["modules-all", "modules", "crates", "patches"]),
        ));
    }
    let mut module_tests: Option<Option<BTreeSet<String>>> = if modules_all || seen.has("harness") {
        Some(None)
    } else if built.is_empty() {
        None
    } else {
        Some(Some(built))
    };
    let mut plugin_tests: Option<Option<BTreeSet<String>>> = None;
    let mut linux_why = vec![seen.why(if modules_all {
        &["modules-all", "modules", "crates", "harness"]
    } else {
        &["modules-all", "modules", "harness"]
    })];
    if seen.has("patches") || seen.has("sunbird-deny") {
        let why = seen.why(&["patches", "sunbird-deny"]);
        steps.push(step(Kind::SunbirdCheck, why.clone()));
        steps.push(step(Kind::SunbirdAudit, why.clone()));
        let crates = dependents(&cx.sunbird, &names_in(&cx.sunbird, &seen.sunbird));
        steps.extend(sunbird_step(&seen, &crates, why.clone()));
        if seen.sunbird_lock || HARNESS_CRATES.iter().any(|name| crates.contains(*name)) {
            module_tests = Some(None);
            plugin_tests = Some(None);
            linux_why.push(why);
        } else if seen.plugins_lock {
            plugin_tests = Some(None);
            linux_why.push(why);
        } else if !seen.plugins.is_empty() {
            plugin_tests = Some(Some(seen.plugins.clone()));
            linux_why.push(why);
        }
    }
    if seen.has("linux") {
        steps.push(step(Kind::Linux(None), seen.why(&["linux"])));
    } else if let Some(steps_line) = linux_steps(module_tests.as_ref(), plugin_tests.as_ref()) {
        linux_why.retain(|why| !why.is_empty());
        steps.push(step(Kind::Linux(Some(steps_line)), linux_why.join(", ")));
    }
    steps
}

fn sunbird_step(seen: &Seen, crates: &BTreeSet<String>, why: String) -> Option<Step> {
    if seen.sunbird_lock {
        return Some(Step {
            kind: Kind::SunbirdTest,
            why,
        });
    }
    let test: Vec<String> = PACKAGES
        .iter()
        .filter(|name| crates.contains(**name))
        .map(|name| (*name).to_owned())
        .collect();
    let harness = crates.contains("plugin-harness");
    let deny = seen.has("sunbird-deny");
    (deny || harness || !test.is_empty()).then_some(Step {
        kind: Kind::SunbirdCrates {
            deny,
            test,
            harness,
        },
        why,
    })
}

fn linux_steps(
    modules: Option<&Option<BTreeSet<String>>>,
    plugins: Option<&Option<BTreeSet<String>>>,
) -> Option<String> {
    let line = |command: &str, names: &Option<BTreeSet<String>>| {
        names
            .iter()
            .flatten()
            .fold(command.to_owned(), |line, name| format!("{line} {name}"))
    };
    let parts: Vec<String> = [
        modules.map(|names| line("cargo xtask module test", names)),
        plugins.map(|names| line("cargo xtask sunbird plugins-test", names)),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(" && "))
}

fn members(workspace: &Path) -> Result<Vec<Member>, XtaskError> {
    let value: serde_json::Value =
        serde_json::from_slice(&metadata(workspace, &["--no-deps", "--offline"])?)?;
    let root = Path::new(value["workspace_root"].as_str().unwrap_or_default());
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    Ok(value["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|package| {
            let manifest = Path::new(package["manifest_path"].as_str().unwrap_or_default());
            let dir = manifest
                .parent()
                .and_then(|dir| dir.strip_prefix(root).ok())
                .map_or_else(String::new, |dir| {
                    dir.components()
                        .map(|part| part.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/")
                });
            Member {
                name: text(&package["name"]),
                dir,
                deps: package["dependencies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|dep| dep["path"].is_string())
                    .map(|dep| text(&dep["name"]))
                    .collect(),
            }
        })
        .collect())
}

fn changed(root: &Path, base: &str) -> Result<(String, Vec<String>), XtaskError> {
    let merge_base = git(root, &["merge-base", base, "HEAD"])?;
    let diff = git(
        root,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "--ignore-submodules=all",
            &merge_base,
        ],
    )?;
    let files: BTreeSet<String> = diff
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    Ok((merge_base, files.into_iter().collect()))
}

fn touched(root: &Path, merge_base: &str, changed: &[String]) -> BTreeMap<String, Vec<String>> {
    changed
        .iter()
        .filter(|path| {
            path.starts_with("patches/sunbird/")
                && Path::new(path)
                    .extension()
                    .is_some_and(|ext| ext == "patch")
        })
        .map(|path| {
            let now = std::fs::read_to_string(root.join(path)).unwrap_or_default();
            let then = git(root, &["show", &format!("{merge_base}:{path}")]).unwrap_or_default();
            let mut files = touches(&now, &[""]);
            files.extend(touches(&then, &[""]));
            (path.clone(), files)
        })
        .collect()
}

fn context(root: &Path, changed: &[String]) -> Result<Context, XtaskError> {
    let modules_toml = std::fs::read_to_string(root.join("modules/Cargo.toml"))
        .map_err(io_err("modules/Cargo.toml"))?;
    let crates = members(root)?;
    let module_deps = crates
        .iter()
        .filter(|member| modules_toml.contains(&format!("../{}\"", member.dir)))
        .map(|member| member.name.clone())
        .collect();
    let sunbird = if changed.iter().any(|path| path.starts_with("patches/")) {
        members(&root.join("vendor/sunbird"))?
    } else {
        Vec::new()
    };
    Ok(Context {
        crates,
        sunbird,
        modules: members(&root.join("modules"))?,
        module_deps,
    })
}

fn cargo(dir: &Path) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(dir);
    command
}

fn packages<'a>(command: &'a mut Command, names: Option<&Vec<String>>) -> &'a mut Command {
    match names {
        None => command.arg("--workspace"),
        Some(names) => command.args(names.iter().flat_map(|name| ["-p", name.as_str()])),
    }
}

fn execute(root: &Path, base: &str, kind: &Kind) -> Result<(), XtaskError> {
    match kind {
        Kind::Commits => commits::run(&format!("{base}..HEAD")),
        Kind::Fmt => exec(cargo(root).args(["fmt", "--check"])),
        Kind::Machete => exec(
            Command::new("cargo-machete")
                .current_dir(root)
                .arg("crates"),
        ),
        Kind::Deny => exec(cargo(root).args(["deny", "check"])),
        Kind::Clippy(names) => run(packages(
            cargo(root).args(["clippy", "--locked", "--all-targets"]),
            names.as_ref(),
        )
        .args(["--", "-D", "warnings"])),
        Kind::Test(names) => run(packages(
            cargo(root).args(["test", "--locked"]),
            names.as_ref(),
        )),
        Kind::ModuleClippy(names) => {
            let mut command = cargo(root);
            command.args([
                "clippy",
                "--manifest-path",
                "modules/Cargo.toml",
                "--target",
                "wasm32-unknown-unknown",
            ]);
            if let Some(names) = names {
                packages(&mut command, Some(names));
            }
            run(command.args(["--", "-D", "warnings"]))
        }
        Kind::ModuleCheck => module::check(),
        Kind::SunbirdCheck => sunbird::check(),
        Kind::SunbirdAudit => audit::run(),
        Kind::SunbirdTest => patched::test(true),
        Kind::SunbirdCrates {
            deny,
            test,
            harness,
        } => {
            let target = root.join("target/sunbird");
            with_patched_at(&root.join("target/sunbird-tree"), |tree| {
                if *deny {
                    deny_in(root, tree)?;
                }
                if !test.is_empty() {
                    run(packages(
                        cargo(tree)
                            .env("CARGO_TARGET_DIR", &target)
                            .args(["test", "--locked", "--target", TARGET]),
                        Some(test),
                    ))?;
                }
                if *harness {
                    run(cargo(tree)
                        .env("CARGO_TARGET_DIR", &target)
                        .args(CHECK_ARGS))?;
                }
                Ok(())
            })
        }
        Kind::Linux(steps) => module::linux_check(root, steps.as_deref()),
    }
}

fn seconds(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!("{}m{:02}s", secs / 60, secs % 60)
}

fn free_running_exe() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    if !cfg!(windows) || exe.file_name().is_none_or(|name| name != "xtask.exe") {
        return;
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("xtask-gate-")
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let _ = std::fs::rename(
        &exe,
        dir.join(format!("xtask-gate-{}.exe", std::process::id())),
    );
}

const PASSED: &str = "target/gate-passed.txt";

#[must_use]
pub fn passed_for(root: &Path, commit: &str) -> bool {
    std::fs::read_to_string(root.join(PASSED)).is_ok_and(|passed| passed.trim() == commit)
}

pub fn gate(args: &GateArgs) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let (merge_base, changed) = changed(&root, &args.base)?;
    let touched = touched(&root, &merge_base, &changed);
    let steps = plan(&changed, &touched, &context(&root, &changed)?, args.full);
    println!(
        "gate against {} ({}), {} changed files",
        args.base,
        &merge_base[..merge_base.len().min(10)],
        changed.len()
    );
    for step in &steps {
        println!("  {}: {}", step.kind, step.why);
    }
    if args.dry_run {
        return Ok(());
    }
    free_running_exe();
    let started = Instant::now();
    let mut ran = Vec::new();
    for step in &steps {
        println!("==> {} ({})", step.kind, step.why);
        let at = Instant::now();
        let result = execute(&root, &args.base, &step.kind);
        ran.push(format!("{} {}", seconds(at.elapsed()), step.kind));
        if let Err(err) = result {
            println!(
                "gate failed at {} after {}",
                step.kind,
                seconds(started.elapsed())
            );
            return Err(err);
        }
    }
    println!("gate passed in {}", seconds(started.elapsed()));
    if args.full
        && let Ok(commit) = clean_commit(&root)
    {
        let path = root.join(PASSED);
        std::fs::write(&path, commit).map_err(io_err(path.display().to_string()))?;
    }
    for line in ran {
        println!("  {line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, dir: &str, deps: &[&str]) -> Member {
        Member {
            name: name.to_owned(),
            dir: dir.to_owned(),
            deps: deps.iter().map(|dep| (*dep).to_owned()).collect(),
        }
    }

    fn cx() -> Context {
        Context {
            crates: vec![
                member("plumecord-manifest", "crates/plumecord-manifest", &[]),
                member("plumecord-themes", "crates/plumecord-themes", &[]),
                member("plumecord-update", "crates/plumecord-update", &[]),
                member(
                    "xtask",
                    "crates/xtask",
                    &["plumecord-manifest", "plumecord-themes"],
                ),
            ],
            sunbird: vec![
                member("phoenix-hook", "crates/hook", &[]),
                member("phoenix-runtime", "crates/runtime", &[]),
                member(
                    "phoenix-runtime-desktop",
                    "crates/runtime-desktop",
                    &["phoenix-hook", "phoenix-runtime"],
                ),
                member(
                    "plugin-harness",
                    "crates/plugin-harness",
                    &["phoenix-runtime"],
                ),
            ],
            modules: vec![member("message-logger", "message-logger", &[])],
            module_deps: BTreeSet::from(["plumecord-manifest".to_owned()]),
        }
    }

    fn kinds(changed: &[&str], touched: &[(&str, &[&str])]) -> Vec<Kind> {
        let changed: Vec<String> = changed.iter().map(|path| (*path).to_owned()).collect();
        let touched = touched
            .iter()
            .map(|(patch, files)| {
                (
                    (*patch).to_owned(),
                    files.iter().map(|file| (*file).to_owned()).collect(),
                )
            })
            .collect();
        plan(&changed, &touched, &cx(), false)
            .into_iter()
            .map(|step| step.kind)
            .collect()
    }

    const CHEAP: [Kind; 3] = [Kind::Commits, Kind::Fmt, Kind::Machete];

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn notes_inside_crates_modules_and_tools_run_only_the_cheap_checks() {
        assert_eq!(
            kinds(
                &[
                    "crates/plumecord-sdk/README.md",
                    "modules/message-logger/NOTES.txt",
                    "tools/linux-check/README.md",
                    "patches/sunbird/README.md",
                    "vendor/sunbird/README.md",
                ],
                &[]
            ),
            CHEAP
        );
    }

    #[test]
    fn changes_are_commits_since_the_base_and_tracked_edits_only() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let write = |path: &str| {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, path).unwrap();
        };
        write("crates/a/src/lib.rs");
        write("crates/b/src/lib.rs");
        git(root, &["init", "-q", "-b", "main"]).unwrap();
        git(root, &["add", "."]).unwrap();
        git(root, &["commit", "-q", "-m", "base"]).unwrap();
        write("modules/m/src/lib.rs");
        git(root, &["add", "."]).unwrap();
        git(root, &["commit", "-q", "-m", "next"]).unwrap();
        std::fs::write(root.join("crates/b/src/lib.rs"), "edited").unwrap();
        write("crates/c/README.md");
        write("crates/c/src/lib.rs");
        let (_, files) = changed(root, "HEAD~1").unwrap();
        assert_eq!(files, ["crates/b/src/lib.rs", "modules/m/src/lib.rs"]);
        std::fs::create_dir_all(root.join("crates/d/src")).unwrap();
        git(root, &["mv", "crates/a/src/lib.rs", "crates/d/src/lib.rs"]).unwrap();
        let (_, files) = changed(root, "HEAD").unwrap();
        assert!(
            files.contains(&"crates/a/src/lib.rs".to_owned()),
            "{files:?}"
        );
    }

    #[test]
    fn a_crate_change_checks_the_crate_and_its_dependents() {
        let mut want = CHEAP.to_vec();
        want.push(Kind::Clippy(Some(names(&["plumecord-themes", "xtask"]))));
        want.push(Kind::Test(Some(names(&["plumecord-themes", "xtask"]))));
        assert_eq!(kinds(&["crates/plumecord-themes/src/lib.rs"], &[]), want);
    }

    #[test]
    fn a_crate_the_modules_use_reaches_every_module() {
        let got = kinds(&["crates/plumecord-manifest/src/lib.rs"], &[]);
        assert!(got.contains(&Kind::ModuleClippy(None)));
        assert!(got.contains(&Kind::ModuleCheck));
        assert!(got.contains(&Kind::Linux(Some("cargo xtask module test".to_owned()))));
        let changed = ["crates/plumecord-manifest/src/lib.rs".to_owned()];
        for step in plan(&changed, &BTreeMap::new(), &cx(), false) {
            assert!(!step.why.is_empty(), "{:?}", step.kind);
        }
    }

    #[test]
    fn a_module_change_runs_only_that_module() {
        let mut want = CHEAP.to_vec();
        want.push(Kind::ModuleClippy(Some(names(&["message-logger"]))));
        want.push(Kind::ModuleCheck);
        want.push(Kind::Linux(Some(
            "cargo xtask module test message-logger".to_owned(),
        )));
        assert_eq!(kinds(&["modules/message-logger/src/lib.rs"], &[]), want);
        let manifest_only = kinds(&["modules/sidebar/module.toml"], &[]);
        assert_eq!(manifest_only.last(), Some(&Kind::ModuleCheck));
    }

    #[test]
    fn a_patch_tests_the_sunbird_crates_it_reaches() {
        let got = kinds(
            &["patches/sunbird/0050-fix-hook.patch"],
            &[(
                "patches/sunbird/0050-fix-hook.patch",
                &["crates/hook/src/lib.rs"],
            )],
        );
        assert!(got.contains(&Kind::SunbirdCheck));
        assert!(got.contains(&Kind::SunbirdAudit));
        assert!(got.contains(&Kind::ModuleCheck));
        assert!(got.contains(&Kind::SunbirdCrates {
            deny: false,
            test: vec![
                "phoenix-hook".to_owned(),
                "phoenix-runtime-desktop".to_owned(),
            ],
            harness: false,
        }));
        assert!(
            !got.iter()
                .any(|kind| matches!(kind, Kind::Linux(_) | Kind::SunbirdTest))
        );
    }

    #[test]
    fn a_runtime_patch_reaches_the_harness_and_the_linux_tests() {
        let got = kinds(
            &["patches/sunbird/0051-x.patch"],
            &[(
                "patches/sunbird/0051-x.patch",
                &["crates/runtime/src/lib.rs"],
            )],
        );
        assert!(got.contains(&Kind::SunbirdCrates {
            deny: false,
            test: vec![
                "phoenix-runtime".to_owned(),
                "phoenix-runtime-desktop".to_owned()
            ],
            harness: true,
        }));
        assert!(got.contains(&Kind::Linux(Some(
            "cargo xtask module test && cargo xtask sunbird plugins-test".to_owned()
        ))));
    }

    #[test]
    fn a_plugin_patch_runs_that_plugin_on_linux() {
        let got = kinds(
            &["patches/sunbird/0052-x.patch"],
            &[(
                "patches/sunbird/0052-x.patch",
                &["plugins/read-all/src/lib.rs"],
            )],
        );
        assert_eq!(
            got.last(),
            Some(&Kind::Linux(Some(
                "cargo xtask sunbird plugins-test read-all".to_owned()
            )))
        );
    }

    #[test]
    fn a_plugins_lockfile_patch_runs_every_plugin() {
        let got = kinds(
            &["patches/sunbird/0053-x.patch"],
            &[("patches/sunbird/0053-x.patch", &["plugins/Cargo.lock"])],
        );
        assert_eq!(
            got.last(),
            Some(&Kind::Linux(Some(
                "cargo xtask sunbird plugins-test".to_owned()
            )))
        );
    }

    #[test]
    fn a_lockfile_patch_runs_the_whole_sunbird_test() {
        let got = kinds(
            &["patches/sunbird/0080-chore-lock.patch"],
            &[("patches/sunbird/0080-chore-lock.patch", &["Cargo.lock"])],
        );
        assert!(got.contains(&Kind::SunbirdTest));
    }

    #[test]
    fn the_pin_or_full_runs_everything() {
        let pin = kinds(&["vendor/sunbird.pin"], &[]);
        assert!(pin.contains(&Kind::SunbirdTest));
        assert!(pin.contains(&Kind::Linux(None)));
        assert!(pin.contains(&Kind::Clippy(None)));
        let full = plan(&[], &BTreeMap::new(), &cx(), true);
        assert_eq!(full.len(), 11);
        assert!(
            full.iter()
                .all(|step| step.why == "--full" || step.why == "always")
        );
    }

    #[test]
    fn workspace_manifests_run_deny_and_the_whole_workspace() {
        let got = kinds(&["Cargo.lock"], &[]);
        assert!(got.contains(&Kind::Deny));
        assert!(got.contains(&Kind::Test(None)));
        let crate_manifest = kinds(&["crates/plumecord-update/Cargo.toml"], &[]);
        assert!(crate_manifest.contains(&Kind::Deny));
        assert!(crate_manifest.contains(&Kind::Test(Some(names(&["plumecord-update"])))));
    }

    #[test]
    fn dependents_follow_the_graph_transitively() {
        let members = vec![
            member("a", "a", &[]),
            member("b", "b", &["a"]),
            member("c", "c", &["b"]),
            member("d", "d", &[]),
        ];
        let found = dependents(&members, &BTreeSet::from(["a".to_owned()]));
        assert_eq!(found, BTreeSet::from(["a", "b", "c"].map(str::to_owned)));
    }

    #[test]
    fn reasons_name_the_paths() {
        let steps = plan(
            &[
                "crates/plumecord-update/src/a.rs".to_owned(),
                "crates/plumecord-update/src/b.rs".to_owned(),
            ],
            &BTreeMap::new(),
            &cx(),
            false,
        );
        assert_eq!(steps[3].why, "crates/plumecord-update/src/a.rs and 1 more");
    }
}
