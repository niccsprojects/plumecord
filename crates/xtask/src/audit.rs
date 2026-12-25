use std::path::{Path, PathBuf};

use crate::XtaskError;

pub const MARKERS: &[&str] = &[
    "SUNBIRD_GATE_ONLY",
    "open_gate_only",
    "channel_gate",
    "access gate only",
    "phoenix-app-access",
    "app-access-desktop",
    "redeem.saarland",
    "workers.dev",
    "set_staff_enabled",
    "flag_override",
    "build_expiry",
    "ToggleStaff",
    "dl2.discordapp",
    "DiscordPhoenix",
    "sunbird.tools",
    "listed_crc",
    "switch_entrypoint",
    "phoenix-switch",
    "client_access",
    "access_enforced",
    "access_gate",
    "ACCESS_GATE",
    "access_evaluator",
    "force_engine",
    "install_discord",
    "full.distro",
    "updates/distributions",
    "plugin_registry",
    "sunbird-tools.github.io",
    "fetch_catalog",
    "install_listed",
    "fetch_verified",
    "builtin_analytics",
    "BUILTIN_ANALYTICS",
    "claim_startup",
    "check_crc",
    "expected_crc",
    "download_released",
    "patch_page_visibility",
    "settings_visibility",
    "premium_spotify",
    "SPOTIFY_PREMIUM",
    "SpotifyAnswer",
    "spotify-free-listen-along",
    "gpui/actions",
    "unredact",
    "plugin_list",
    "stage_for_loader",
    "discord_pins",
    "discord_prompt",
    "install_loader",
    "install_update",
    "WH_KEYBOARD_LL",
    "global_keys",
];

const CRATES: [&str; 9] = [
    "inject",
    "loader",
    "runtime",
    "runtime-desktop",
    "ui-desktop",
    "sigs",
    "hook",
    "patcher",
    "sigscan",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub file: PathBuf,
    pub line: usize,
    pub marker: String,
}

#[must_use]
pub fn scan(root: &Path, markers: &[&str]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for name in CRATES {
        walk(&root.join("crates").join(name), markers, &mut hits);
    }
    hits
}

fn walk(dir: &Path, markers: &[&str], hits: &mut Vec<Hit>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                walk(&path, markers, hits);
            }
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            for marker in markers.iter().filter(|marker| line.contains(**marker)) {
                hits.push(Hit {
                    file: path.clone(),
                    line: index + 1,
                    marker: (*marker).to_owned(),
                });
            }
        }
    }
}

pub fn audit(root: &Path, markers: &[&str]) -> Result<Vec<Hit>, XtaskError> {
    for name in CRATES {
        let dir = root.join("crates").join(name);
        if !dir.is_dir() {
            return Err(XtaskError::AuditDirMissing(dir.display().to_string()));
        }
    }
    Ok(scan(root, markers))
}

pub fn run() -> Result<(), XtaskError> {
    let hits = crate::sunbird::with_patched("audit", |root| {
        let hits = audit(root, MARKERS)?;
        Ok(hits
            .iter()
            .map(|hit| {
                let file = hit.file.strip_prefix(root).unwrap_or(&hit.file);
                format!("{}:{}: {}", file.display(), hit.line, hit.marker)
            })
            .collect::<Vec<_>>())
    })?;
    for hit in &hits {
        println!("{hit}");
    }
    if hits.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::Audit(hits.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_fails_on_a_missing_dir() {
        let dir = tempfile::tempdir().unwrap();
        for name in CRATES.iter().skip(1) {
            std::fs::create_dir_all(dir.path().join("crates").join(name)).unwrap();
        }
        assert!(matches!(
            audit(dir.path(), MARKERS),
            Err(XtaskError::AuditDirMissing(path)) if path.ends_with("inject")
        ));
        std::fs::create_dir_all(dir.path().join("crates/inject")).unwrap();
        assert_eq!(audit(dir.path(), MARKERS).unwrap(), Vec::new());
    }

    #[test]
    fn scan_finds_markers() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("crates/loader/src");
        let target = dir.path().join("crates/loader/target");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(src.join("clean.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            src.join("lib.rs"),
            "fn a() {}\nlet x = env(\"SUNBIRD_GATE_ONLY\");\nlet y = \"sunbird_gate_only\";\n",
        )
        .unwrap();
        std::fs::write(src.join("blob.bin"), [0xff, 0xfe, b'\n', 0x80]).unwrap();
        std::fs::write(target.join("built.rs"), "SUNBIRD_GATE_ONLY\n").unwrap();

        let hits = scan(dir.path(), &["SUNBIRD_GATE_ONLY", "open_gate_only"]);

        assert_eq!(
            hits,
            [Hit {
                file: src.join("lib.rs"),
                line: 2,
                marker: "SUNBIRD_GATE_ONLY".to_owned(),
            }]
        );
    }
}
