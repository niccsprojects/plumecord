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
    assert!(!found.is_empty());
    found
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
