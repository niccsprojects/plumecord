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
        ("parts:", vec!["contents: read"]),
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
        let builds = ["parts:", "build:"].contains(job);
        assert_eq!(runs("actions/checkout@"), builds, "{job}");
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
