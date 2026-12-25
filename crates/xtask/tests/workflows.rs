use std::fs;
use std::path::Path;

fn workflows() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let mut found: Vec<(String, String)> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                fs::read_to_string(entry.path()).unwrap(),
            )
        })
        .collect();
    found.sort();
    assert_ne!(found, []);
    found
}

fn jobs(text: &str) -> Vec<(&str, Vec<&str>)> {
    let (_, jobs) = text.split_once("\njobs:\n").unwrap();
    let mut found: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in jobs.lines() {
        if line.starts_with("  ") && !line.starts_with("   ") {
            found.push((line.trim(), Vec::new()));
        } else if let Some((_, body)) = found.last_mut() {
            body.push(line);
        }
    }
    found
}

#[test]
fn workflows_start_by_hand_or_for_a_pull_request_behind_a_switch() {
    const HAND: &str = "    if: github.event_name == 'workflow_dispatch'";
    const LIGHT: [&str; 3] = ["lint:", "test:", "modules:"];
    for (name, text) in workflows() {
        let (_, rest) = text.split_once("\non:\n").expect(&name);
        let events: Vec<&str> = rest
            .lines()
            .take_while(|line| line.is_empty() || line.starts_with(' '))
            .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
            .collect();
        if name != "ci.yml" {
            assert_eq!(events, ["  workflow_dispatch:"], "{name}");
            continue;
        }
        assert_eq!(events, ["  workflow_dispatch:", "  pull_request:"]);
        assert!(!text.contains("secrets."));
        let switch = format!("{HAND} || vars.CI_PULL_REQUESTS == 'on'");
        let last = format!(
            "    if: always() && ({})",
            switch.trim_start_matches("    if: ")
        );
        for (job, body) in jobs(&text) {
            let guard = if job == "result:" {
                last.as_str()
            } else if LIGHT.contains(&job) {
                switch.as_str()
            } else {
                HAND
            };
            assert!(body.contains(&guard), "{job}");
        }
    }
}

#[test]
fn every_job_has_a_time_limit() {
    for (name, text) in workflows() {
        for (job, body) in jobs(&text) {
            assert!(
                body.iter()
                    .any(|line| line.starts_with("    timeout-minutes: ")),
                "{name}: {job}"
            );
        }
    }
}

#[test]
fn workflows_use_free_runners_pinned_actions_and_few_rights() {
    for (name, text) in workflows() {
        assert!(
            text.contains("\npermissions:\n  contents: read\n\n")
                || text.contains("\npermissions: {}\n"),
            "{name}"
        );
        for line in text.lines().map(str::trim) {
            if let Some(action) = line.trim_start_matches("- ").strip_prefix("uses: ") {
                let hash = action
                    .split_once('@')
                    .and_then(|(_, rest)| rest.split(' ').next())
                    .unwrap_or_default();
                assert!(
                    hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    "{name}: {line}"
                );
            }
            let runners = line
                .strip_prefix("runs-on: ")
                .or_else(|| line.strip_prefix("os: "));
            for runner in runners.into_iter().flat_map(|list| list.split(',')) {
                let runner = runner.trim().trim_matches(['[', ']']);
                assert!(
                    ["windows-2025", "ubuntu-24.04", "${{ matrix.os }}"].contains(&runner),
                    "{name}: {line}"
                );
            }
        }
    }
}

#[test]
fn the_ci_key_is_only_in_jobs_that_wait_for_an_approval() {
    for (name, text) in workflows() {
        for (job, body) in jobs(&text) {
            let secret = body.iter().any(|line| line.contains("secrets."));
            let waits = body.contains(&"    environment: release");
            assert_eq!(secret, waits, "{name}: {job}");
        }
    }
}

#[test]
fn a_release_is_built_without_rights_and_signed_without_foreign_code() {
    let (_, text) = workflows()
        .into_iter()
        .find(|(name, _)| name == "release.yml")
        .unwrap();
    let jobs = jobs(&text);
    let rights = |body: &[&str]| -> Vec<String> {
        body.iter()
            .skip_while(|line| **line != "    permissions:")
            .skip(1)
            .take_while(|line| line.starts_with("      "))
            .map(|line| line.trim().to_owned())
            .collect()
    };
    let found: Vec<(&str, Vec<String>)> = jobs
        .iter()
        .map(|(job, body)| (*job, rights(body)))
        .collect();
    let wanted = [
        ("build:", vec!["contents: read"]),
        ("attest:", vec!["id-token: write", "attestations: write"]),
        (
            "sign:",
            vec!["actions: read", "attestations: read", "contents: read"],
        ),
        (
            "publish:",
            vec![
                "actions: read",
                "attestations: write",
                "contents: write",
                "id-token: write",
            ],
        ),
    ]
    .map(|(job, rights)| (job, rights.into_iter().map(str::to_owned).collect()));
    assert_eq!(found, wanted);
    for (job, body) in &jobs {
        let runs = |what: &str| body.iter().any(|line| line.contains(what));
        assert!(!runs("cache"), "{job}");
        assert_eq!(runs("actions/checkout@"), *job == "build:", "{job}");
        if *job == "sign:" {
            assert!(!runs("uses:") && !runs("cargo"));
        }
    }
    assert!(
        jobs[0]
            .1
            .contains(&"    if: github.ref == 'refs/heads/main'")
    );
}

#[test]
fn windows_checks_out_with_the_line_ends_of_the_repository() {
    for (name, text) in workflows() {
        for (job, body) in jobs(&text) {
            let checkout = body
                .iter()
                .position(|line| line.contains("uses: actions/checkout@"));
            let windows = body
                .iter()
                .any(|line| line.contains("runs-on: windows") || line.contains("matrix.os"));
            if let Some(at) = checkout.filter(|_| windows) {
                assert_eq!(
                    body[at - 1],
                    "      - run: git config --global core.autocrlf false",
                    "{name}: {job}"
                );
            }
        }
    }
}
