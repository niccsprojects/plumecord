use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_manifest::{Backend, Index};
use plumecord_update::{Channel, TrustStore};
use semver::Version;
use xtask::dist::{
    clean_commit, cross_check, dist, imports, load_modules, refuse_runtime_imports,
    refuse_user_paths, release_flags, take_parts,
};
use xtask::module::{refuse_sends, sends};
use xtask::sunbird::with_patched;
use xtask::{DistArgs, XtaskError};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_index() -> Index {
    load_modules(&root().join("modules")).unwrap_or_else(|err| panic!("{err}"))
}

#[test]
fn declared_grants_match_plugin_source() {
    with_patched("grants-test", |tree| {
        let plugins = tree.join("plugins");
        let index = repo_index();
        cross_check(&index, &plugins).unwrap_or_else(|err| panic!("{err}"));
        let mut stripped = index;
        let backend = stripped
            .modules
            .iter_mut()
            .flat_map(|module| &mut module.toggles)
            .find_map(|toggle| match &mut toggle.backend {
                Backend::SunbirdPlugin { name, grants } if name == "member-count" => Some(grants),
                _ => None,
            })
            .expect("member-count backs a toggle");
        backend.clear();
        let err = cross_check(&stripped, &plugins).unwrap_err();
        assert!(err.to_string().contains("member-count"), "{err}");
        Ok(())
    })
    .unwrap_or_else(|err| panic!("{err}"));
}

#[test]
fn dist_refuses_without_pinned_keys() {
    let out = tempfile::tempdir().unwrap();
    let marker = out.path().join("files/keep.txt");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, b"untouched").unwrap();
    let args = DistArgs {
        channel: Channel::Alpha,
        version: Version::parse("0.1.0-alpha.1").unwrap(),
        serial: 1,
        downgrade_from: Vec::new(),
        notes: None,
        add_key: Vec::new(),
        revoke_key: Vec::new(),
        discord_build: Vec::new(),
        discord_exe: Vec::new(),
        out: Some(out.path().to_path_buf()),
    };
    let err = dist(&args, &TrustStore::default()).unwrap_err();
    assert!(matches!(err, XtaskError::Unpinned), "{err}");
    assert_eq!(std::fs::read(&marker).unwrap(), b"untouched");
}

const NONE: [&str; 0] = [];

#[test]
fn intercept_only_module_may_not_send() {
    assert!(sends("discord_write::send(0, &message);").contains(&"discord_write::send"));
    assert_eq!(sends("use sunbird::plugin::http::fetch;"), ["http::"]);
    assert_eq!(sends("let id = gateway_send(op);"), ["gateway_send"]);
    assert_eq!(sends("mark_read(channel).await;"), ["mark_read"]);
    assert_eq!(sends("authorize(app).await;"), ["authorize"]);
    assert_eq!(sends("send(text);"), ["send("]);
    assert_eq!(sends("queue.send(text);"), ["send("]);
    assert_eq!(sends("let hook = hook_send(0);"), NONE);
    assert_eq!(sends("fn resend() {}"), NONE);
}

#[test]
fn repo_intercept_only_modules_never_send() {
    let index = repo_index();
    let intercepting: BTreeSet<&str> = index
        .modules
        .iter()
        .filter(|module| module.intercept_only)
        .map(|module| module.id.as_str())
        .collect();
    for id in ["privacy-shield", "message-logger", "notifications-pings"] {
        assert!(intercepting.contains(id), "{intercepting:?}");
    }
    refuse_sends(&index, &root().join("modules")).unwrap_or_else(|err| panic!("{err}"));
}

fn image(delayed: bool, dll: &str) -> Vec<u8> {
    let mut image = vec![0u8; 0x400];
    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    let word = |value: u32| value.to_le_bytes();
    put(0, b"MZ");
    put(0x3c, &word(0x40));
    put(0x40, b"PE\0\0");
    put(0x46, &1u16.to_le_bytes());
    put(0x54, &0xf0u16.to_le_bytes());
    put(0x58, &0x20bu16.to_le_bytes());
    let (directory, name) = if delayed { (13, 4) } else { (1, 12) };
    put(0x58 + 112 + directory * 8, &word(0x1000));
    put(0x148 + 12, &word(0x1000));
    put(0x148 + 16, &word(0x200));
    put(0x148 + 20, &word(0x200));
    put(0x200 + name, &word(0x1100));
    put(0x300, dll.as_bytes());
    image
}

#[test]
fn a_binary_that_needs_the_visual_c_runtime_is_refused() {
    for delayed in [false, true] {
        assert_eq!(
            imports(&image(delayed, "KERNEL32.dll")).unwrap(),
            ["kernel32.dll"]
        );
        refuse_runtime_imports("plumecord.exe", &image(delayed, "KERNEL32.dll")).unwrap();
        let err = refuse_runtime_imports("plumecord.exe", &image(delayed, "VCRUNTIME140.dll"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("plumecord.exe imports vcruntime140.dll"),
            "{err}"
        );
    }
    assert!(refuse_runtime_imports("plumecord.dll", b"MZ").is_err());
}

#[test]
fn two_halves_of_one_commit_are_joined() {
    let dir = tempfile::tempdir().unwrap();
    let (parts, files) = (dir.path().join("parts"), dir.path().join("files"));
    let put = |path: &str, bytes: &[u8]| {
        let path = parts.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    put("engine/commit.txt", b"abc");
    put("engine/plumecord.exe", &image(false, "KERNEL32.dll"));
    put("engine/plumecord.dll", &image(true, "KERNEL32.dll"));
    put("plugins/commit.txt", b"abd");
    put("plugins/sigscan.exe", b"MZ");
    put("plugins/plugins/reading.wasm", b"wasm");
    let err = take_parts(&parts, "abc", &files).unwrap_err().to_string();
    assert!(err.contains("the plugins are from commit abd"), "{err}");
    assert!(!files.exists());
    put("plugins/commit.txt", b"abc");
    take_parts(&parts, "abc", &files).unwrap();
    for name in ["plumecord.exe", "plumecord.dll", "plugins/reading.wasm"] {
        assert!(files.join(name).is_file(), "{name}");
    }
    assert!(!files.join("sigscan.exe").exists());
    put("engine/plumecord.dll", &image(false, "VCRUNTIME140.dll"));
    assert!(take_parts(&parts, "abc", &files).is_err());
    fs::remove_dir_all(parts.join("plugins")).unwrap();
    assert!(take_parts(&parts, "abc", &files).is_err());
}

#[test]
fn release_binaries_carry_their_runtime_and_no_user_paths() {
    let flags = release_flags(Path::new("tree")).unwrap();
    assert_eq!(flags[0], "-Ctarget-feature=+crt-static");
    assert_eq!(flags[1], "-Clink-arg=/Brepro");
    let home = std::env::home_dir().unwrap();
    assert!(flags.contains(&format!("--remap-path-prefix={}=home", home.display())));
    assert_eq!(flags.last().unwrap(), "--remap-path-prefix=tree=sunbird");
}

#[test]
fn a_release_names_no_folder_of_the_pc_it_was_built_on() {
    let home = Path::new(r"C:\Users\someone");
    let file = b"\0c:\\users\\Someone\\.cargo\\registry\\src\0";
    let err = refuse_user_paths("plugins/reading.wasm", file, home).unwrap_err();
    assert!(err.to_string().contains("plugins/reading.wasm"), "{err}");
    refuse_user_paths("plumecord.dll", b"cargo\\registry\\src", home).unwrap();
    refuse_user_paths("plumecord.dll", b"", Path::new("")).unwrap();
}

#[test]
fn a_release_needs_committed_sources() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Plumecord",
                "-c",
                "user.email=plumecord@users.noreply.github.com",
            ])
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8(done.stdout).unwrap().trim().to_owned()
    };
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    git(&["init", "--quiet"]);
    write("crates/a/src/lib.rs", "");
    write("docs/a.toml", "");
    git(&["add", "crates/a/src/lib.rs"]);
    git(&["commit", "--quiet", "-m", "feat: a"]);
    write("crates/a/README.md", "notes");
    assert_eq!(
        clean_commit(dir.path()).unwrap(),
        git(&["rev-parse", "HEAD"])
    );
    write("patches/sunbird/0001-a.patch", "new");
    let err = clean_commit(dir.path()).unwrap_err().to_string();
    assert!(err.contains("patches/sunbird/0001-a.patch"), "{err}");
    std::fs::remove_file(dir.path().join("patches/sunbird/0001-a.patch")).unwrap();
    write("crates/a/src/lib.rs", "changed");
    assert!(clean_commit(dir.path()).is_err());
    write("crates/a/src/lib.rs", "");
    assert!(clean_commit(dir.path()).is_ok());
    git(&["mv", "crates/a/src/lib.rs", "crates/a/src/lib.md"]);
    let err = clean_commit(dir.path()).unwrap_err().to_string();
    assert!(err.contains("crates/a/src/lib.rs"), "{err}");
    git(&["mv", "crates/a/src/lib.md", "crates/a/src/lib.rs"]);
    write("vendor/sunbird.pin", "another");
    let err = clean_commit(dir.path()).unwrap_err().to_string();
    assert!(err.contains("vendor/sunbird.pin"), "{err}");
}
