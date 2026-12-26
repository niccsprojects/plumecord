use std::path::Path;

use crate::XtaskError;
use crate::audit::MARKERS;
use crate::sunbird::{git, io_err, paths, read_pin, root, touches, touches_sdk, with_patched};

const UPSTREAM: &str = "origin/main";
const STATE: &str = "vendor/sunbird.reviewed";
const SKIP_SCOPES: [&str; 11] = [
    "ci",
    "docs",
    "nix",
    "plugin-harness",
    "publish",
    "readme",
    "release",
    "scripts",
    "web",
    "mobile",
    "runtime-mobile",
];
const SKIP_PATHS: [&str; 13] = [
    ".github/",
    ".gitattributes",
    ".gitignore",
    "CONTRIBUTING.md",
    "README.md",
    "crates/patcher/",
    "crates/plugin-harness/",
    "crates/runtime-mobile/",
    "docs/",
    "flake.",
    "nix/",
    "scripts/",
    "web/",
];
const LOCATOR_PATHS: [&str; 2] = ["crates/sigs/", "crates/sigscan/"];
const FEATURE_VERBS: [&str; 8] = [
    "add", "allow", "expose", "let", "offer", "place", "show", "support",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Locator,
    Fix,
    Feature,
    Skip,
}

impl Kind {
    const fn label(self) -> &'static str {
        match self {
            Self::Locator => "locator",
            Self::Fix => "fix",
            Self::Feature => "feature",
            Self::Skip => "skip",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub kind: Kind,
    pub wit: bool,
    pub hard_line: Option<&'static str>,
}

fn names_build(subject: &str) -> bool {
    subject
        .split(|c: char| !c.is_ascii_digit())
        .any(|run| run.len() == 6 && run.starts_with('1'))
}

#[must_use]
pub fn kind(subject: &str, files: &[String]) -> Kind {
    let (scope, text) = subject.split_once(": ").unwrap_or(("", subject));
    let skipped = |file: &String| SKIP_PATHS.iter().any(|dir| file.starts_with(dir));
    if SKIP_SCOPES.contains(&scope) || (!files.is_empty() && files.iter().all(skipped)) {
        Kind::Skip
    } else if names_build(subject) {
        Kind::Locator
    } else if FEATURE_VERBS.contains(&text.split(' ').next().unwrap_or_default()) {
        Kind::Feature
    } else if files
        .iter()
        .any(|file| LOCATOR_PATHS.iter().any(|dir| file.starts_with(dir)))
    {
        Kind::Locator
    } else {
        Kind::Fix
    }
}

#[must_use]
pub fn hard_line(diff: &str) -> Option<&'static str> {
    diff.lines()
        .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
        .find_map(|line| MARKERS.iter().find(|marker| line.contains(**marker)))
        .copied()
}

#[must_use]
pub fn parse(log: &str) -> Vec<Commit> {
    log.split('\x1e')
        .filter_map(|record| {
            let (head, diff) = record.split_once('\n').unwrap_or((record, ""));
            let (sha, subject) = head.split_once('\x1f')?;
            let files = touches(diff, &[""]);
            Some(Commit {
                sha: sha.trim().to_owned(),
                subject: subject.to_owned(),
                kind: kind(subject, &files),
                wit: !touches_sdk(diff).is_empty(),
                hard_line: hard_line(diff),
            })
        })
        .collect()
}

pub fn advance(repo: &Path, state: &Path, rev: &str) -> Result<String, XtaskError> {
    let from = read_pin(state)?;
    let to = git(
        repo,
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )?;
    if git(repo, &["merge-base", "--is-ancestor", &from, &to]).is_err() {
        return Err(XtaskError::Build(format!(
            "{rev} does not follow the last reviewed commit {from}"
        )));
    }
    std::fs::write(state, format!("{to}\n")).map_err(io_err(state.display().to_string()))?;
    Ok(to)
}

fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

fn flags(commit: &Commit) -> String {
    let mut flags = Vec::new();
    if commit.wit {
        flags.push("WIT/SDK, hold for the pin bump".to_owned());
    }
    if let Some(marker) = commit.hard_line {
        flags.push(format!("hard line: adds {marker}"));
    }
    if flags.is_empty() {
        String::new()
    } else {
        format!("  [{}]", flags.join("; "))
    }
}

fn list(submodule: &Path, from: &str) -> Result<(), XtaskError> {
    let head = git(submodule, &["rev-parse", UPSTREAM])?;
    let log = git(
        submodule,
        &[
            "log",
            "--reverse",
            "--no-merges",
            "-p",
            "--format=%x1e%H%x1f%s",
            &format!("{from}..{head}"),
        ],
    )?;
    let mut commits = parse(&log);
    commits.sort_by_key(|commit| (commit.kind, commit.wit));
    println!(
        "{} commits from {} to {UPSTREAM} {}",
        commits.len(),
        short(from),
        short(&head)
    );
    for commit in &commits {
        println!(
            "{:<8} {}  {}{}",
            commit.kind.label(),
            short(&commit.sha),
            commit.subject,
            flags(commit)
        );
    }
    println!(
        "test picks with cargo xtask sunbird upstream --try <sha>..., then record the review with --reviewed {}",
        short(&head)
    );
    Ok(())
}

fn try_picks(picks: &[String]) -> Result<(), XtaskError> {
    let (submodule, _, _) = paths()?;
    for pick in picks {
        git(
            &submodule,
            &["rev-parse", "--verify", &format!("{pick}^{{commit}}")],
        )?;
    }
    with_patched("upstream", |tree| {
        let mut clean = Vec::new();
        for pick in picks {
            let subject = git(tree, &["log", "-1", "--format=%s", pick])?;
            if git(tree, &["cherry-pick", "-x", pick]).is_ok() {
                println!("clean     {}  {subject}", short(pick));
                clean.push(short(pick).to_owned());
                continue;
            }
            let unmerged = git(tree, &["diff", "--name-only", "--diff-filter=U"])?;
            if unmerged.is_empty() {
                git(tree, &["cherry-pick", "--skip"])?;
                println!("empty     {}  {subject}", short(pick));
            } else {
                git(tree, &["cherry-pick", "--abort"])?;
                println!(
                    "conflict  {}  {subject}: {}",
                    short(pick),
                    unmerged.replace('\n', ", ")
                );
            }
        }
        println!("applies in this order: {}", clean.join(" "));
        Ok(())
    })
}

pub fn run(picks: &[String], reviewed: Option<&str>) -> Result<(), XtaskError> {
    let (submodule, _, _) = paths()?;
    let state = root().join(STATE);
    git(&submodule, &["fetch", "--quiet", "origin", "main"])?;
    if let Some(rev) = reviewed {
        let to = advance(&submodule, &state, rev)?;
        println!("reviewed upstream up to {to}");
        Ok(())
    } else if picks.is_empty() {
        list(&submodule, &read_pin(&state)?)
    } else {
        try_picks(picks)
    }
}
