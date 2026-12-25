use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use semver::Version;
use xtask::source::{PORTED, source_text, write_archive};

fn git(dir: &Path, args: &[&str]) -> String {
    let done = Command::new("git")
        .args(["-c", "user.name=Plumecord"])
        .args(["-c", "user.email=plumecord@users.noreply.github.com"])
        .args(["-c", "core.autocrlf=false"])
        .args(["-c", "protocol.file.allow=always"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

fn commit(dir: &Path, files: &[(&str, &str)]) -> String {
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "feat: step"]);
    git(dir, &["rev-parse", "HEAD"])
}

fn listed(zip: &Path) -> Vec<String> {
    let bytes = fs::read(zip).unwrap();
    let mut found = Vec::new();
    for at in 0..bytes.len().saturating_sub(46) {
        if bytes[at..].starts_with(b"PK\x01\x02") {
            let len = usize::from(u16::from_le_bytes([bytes[at + 28], bytes[at + 29]]));
            found.push(String::from_utf8_lossy(&bytes[at + 46..at + 46 + len]).into_owned());
        }
    }
    found
}

#[test]
fn the_source_archive_holds_the_patched_engine_and_nothing_private() {
    let dir = tempfile::tempdir().unwrap();
    let (upstream, root) = (dir.path().join("upstream"), dir.path().join("root"));
    for repo in [&upstream, &root] {
        fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q"]);
    }
    let pin = commit(
        &upstream,
        &[
            ("engine.rs", "pinned\n"),
            ("web/plugins/frida-gadget-1-android.so.gz", "binary\n"),
        ],
    );
    let address = upstream.display().to_string();
    git(
        &root,
        &["submodule", "add", "-q", &address, "vendor/sunbird"],
    );
    let line = format!("{pin}\n");
    let files = [
        ("Cargo.toml", "own\n"),
        ("vendor/sunbird.pin", line.as_str()),
        (".gitmodules", "[submodule \"vendor/sunbird\"]\n"),
    ];
    let head = commit(&root, &files);
    let tree = dir.path().join("tree");
    git(
        &root.join("vendor/sunbird"),
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &tree.display().to_string(),
        ],
    );
    commit(&tree, &[("patched.rs", "changed\n")]);
    let version = Version::new(0, 1, 0);
    let zip = write_archive(&root, &tree, &head, &version, dir.path()).unwrap();
    assert_eq!(zip.file_name().unwrap(), "Plumecord-0.1.0-source.zip");
    let files: BTreeSet<String> = listed(&zip)
        .into_iter()
        .filter(|name| !name.ends_with('/'))
        .collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    assert_eq!(
        files,
        [
            "Plumecord-0.1.0/.gitmodules",
            "Plumecord-0.1.0/Cargo.toml",
            "Plumecord-0.1.0/SOURCE-COMMIT.txt",
            "Plumecord-0.1.0/target/sunbird-tree/engine.rs",
            "Plumecord-0.1.0/target/sunbird-tree/patched.rs",
            "Plumecord-0.1.0/vendor/sunbird.pin",
            "Plumecord-0.1.0/vendor/sunbird/engine.rs",
        ]
    );
    let home = std::env::home_dir().unwrap().display().to_string();
    let head = commit(&root, &[("notes.toml", &format!("path = '{home}'\n"))]);
    let err = write_archive(&root, &tree, &head, &version, dir.path())
        .unwrap_err()
        .to_string();
    assert!(err.contains("notes.toml"), "{err}");
}

#[test]
fn credits_name_every_plugin_with_gpl_parts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let credits = fs::read_to_string(root.join("CREDITS.md")).unwrap();
    let (_, section) = credits
        .split_once("### GPL-3.0 parts in these plugins")
        .expect("CREDITS.md has the section");
    let listed: Vec<&str> = section
        .lines()
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|line| line.strip_prefix("| ")?.split(" | ").nth(1))
        .filter(|name| !matches!(*name, "Plugin" | "---"))
        .collect();
    assert_eq!(listed, PORTED);
}

#[test]
fn the_source_note_names_the_licence_of_every_part() {
    let names = |name: &str| BTreeSet::from([name.to_owned()]);
    let text = source_text(
        &Version::new(0, 1, 0),
        "abc",
        "def",
        &names("message-logger"),
        &["member-count", "quick-delete"].map(str::to_owned).into(),
    );
    let (gpl, rest) = text.split_once("Under the EUPL 1.2").unwrap();
    let (engine, own) = rest.split_once("Under the GPL 3.0 or later").unwrap();
    for file in [
        "plumecord.exe",
        "plumecord.dll",
        "plugins/member-count.wasm",
    ] {
        assert!(gpl.contains(file), "{text}");
    }
    assert!(gpl.contains("GPL 3.0"), "{text}");
    assert!(engine.contains("plugins/quick-delete.wasm"), "{text}");
    assert!(!engine.contains("member-count"), "{text}");
    assert!(own.contains("plugins/message-logger.wasm"), "{text}");
    assert!(own.contains("Plumecord-0.1.0-source.zip"), "{text}");
    assert!(own.contains("THIRD-PARTY.txt"), "{text}");
    assert!(
        own.contains("https://github.com/niccsprojects/plumecord/releases/tag/v0.1.0"),
        "{text}"
    );
    assert!(!text.replace("\r\n", "").contains('\n'));
}
