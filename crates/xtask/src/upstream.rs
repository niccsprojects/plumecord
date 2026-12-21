use std::path::Path;

use crate::XtaskError;
use crate::audit::MARKERS;
use crate::sunbird::{SDK_PATHS, git, io_err, paths, read_pin, root, touches, with_patched};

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
pub fn wit(files: &[String]) -> bool {
    files
        .iter()
        .any(|file| SDK_PATHS.iter().any(|dir| file.starts_with(dir)))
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
                wit: wit(&files),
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
        return Err(XtaskError::Upstream(format!(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn locators_and_discord_builds_come_before_fixes_and_features() {
        let cases = [
            (
                "sigs: keep a spill past a paired word store",
                &["crates/sigs/src/index/flow.rs"][..],
                Kind::Locator,
            ),
            (
                "desktop: support message actions and deleted message folds on 2.0.101652",
                &["crates/runtime-desktop/src/message_toolbar.rs"][..],
                Kind::Locator,
            ),
            (
                "desktop: cut text after a long name instead of the name",
                &["crates/runtime-desktop/src/header.rs"][..],
                Kind::Fix,
            ),
            (
                "runtime: avoid full table scans in message and channel lookups",
                &["crates/runtime/src/store.rs"][..],
                Kind::Fix,
            ),
            (
                "plugins: add horizontal-server-list",
                &[
                    "crates/sigs/src/locate/guild_list.rs",
                    "crates/sdk/src/lib.rs",
                ][..],
                Kind::Feature,
            ),
            (
                "plugins: add fake-profile-themes",
                &["plugins/fake-profile-themes/src/lib.rs", "README.md"][..],
                Kind::Feature,
            ),
            (
                "runtime-desktop: let plugins read and pick a theme's params",
                &["crates/runtime-desktop/src/js/themes.rs"][..],
                Kind::Feature,
            ),
            (
                "release: 0.8.6",
                &["Cargo.toml", "Cargo.lock"][..],
                Kind::Skip,
            ),
            (
                "runtime-mobile: rework the Sunbird settings pages",
                &["crates/sigs/src/mobile.rs"][..],
                Kind::Skip,
            ),
            (
                "plugin-harness: count servers as real only past 1 << 52",
                &["crates/plugin-harness/src/fake.rs"][..],
                Kind::Skip,
            ),
        ];
        for (subject, paths, expected) in cases {
            assert_eq!(kind(subject, &files(paths)), expected, "{subject}");
        }
        assert!(Kind::Locator < Kind::Fix && Kind::Fix < Kind::Feature);
    }

    #[test]
    fn hard_lines_are_found_only_in_added_lines() {
        assert_eq!(
            hard_line("+++ b/x.rs\n+    remove_build_expiry(&image);\n"),
            Some("build_expiry")
        );
        assert_eq!(hard_line("-    remove_build_expiry(&image);\n x\n"), None);
    }

    #[test]
    fn parses_a_log_with_patches() {
        let log = "\x1eaaaa\x1fsigs: find x\n\ndiff --git a/crates/sigs/a.rs b/crates/sigs/a.rs\n+y\n\
                   \x1ebbbb\x1fplugins: add z\n\ndiff --git a/wit/ui.wit b/wit/ui.wit\n+w\n";
        let commits = parse(log);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].sha, "aaaa");
        assert_eq!(commits[0].kind, Kind::Locator);
        assert!(!commits[0].wit);
        assert_eq!(commits[1].kind, Kind::Feature);
        assert!(commits[1].wit);
    }

    #[test]
    fn the_review_state_only_moves_forward() {
        let repo = tempfile::tempdir().unwrap();
        let dir = repo.path();
        git(dir, &["init", "-q"]).unwrap();
        let commit = |name: &str| {
            git(dir, &["commit", "-q", "--allow-empty", "-m", name]).unwrap();
            git(dir, &["rev-parse", "HEAD"]).unwrap()
        };
        let first = commit("first");
        let second = commit("second");
        let state = dir.join("sunbird.reviewed");
        std::fs::write(&state, format!("{first}\n")).unwrap();

        assert_eq!(advance(dir, &state, "HEAD").unwrap(), second);
        assert_eq!(read_pin(&state).unwrap(), second);
        assert!(matches!(
            advance(dir, &state, &first),
            Err(XtaskError::Upstream(_))
        ));
        assert_eq!(read_pin(&state).unwrap(), second);
        assert!(advance(dir, &state, "nope").is_err());
    }
}
