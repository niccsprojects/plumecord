use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_discovery::compat::CompatCache;
use plumecord_discovery::handover::{Home, foreign_version_dll, used};
use tempfile::TempDir;

const LAUNCHER: &str = "MZ discord-launcher-capability-version=2; and more";

fn old_app(local: &Path, folder: &str, exe: &str) -> PathBuf {
    let root = local.join(folder);
    fs::create_dir_all(root.join("app-1.0.9275")).unwrap();
    fs::write(root.join("app-1.0.9275").join(exe), "MZ").unwrap();
    fs::write(root.join(exe), LAUNCHER).unwrap();
    choose(&root, "distribution = \"app\"\n");
    root
}

fn choose(root: &Path, text: &str) {
    fs::write(root.join("launcher_settings.toml"), text).unwrap();
}

fn stable(pc: &TempDir) -> (PathBuf, Home) {
    let root = old_app(pc.path(), "Discord", "Discord.exe");
    let home = used(pc.path(), Some(&root), &CompatCache::default()).unwrap();
    (root, home)
}

#[test]
fn a_link_is_passed_as_one_argument_like_discord_registers_it() {
    let pc = tempfile::tempdir().unwrap();
    let (_, home) = stable(&pc);
    let given = |link: &str| ["--", "--url", "--", link].map(OsString::from);
    for link in [
        "discord://-/channels/1/2",
        "DISCORD://invite/abc?x=1&y=%22a%20b%22",
        "discord:/x;calc|calc&calc",
        "discord://--processStart",
    ] {
        assert_eq!(
            home.link_args(&given(link)),
            Some(["--url", "--", link].map(OsString::from).to_vec())
        );
    }
    for link in [
        "",
        "discord",
        "https://discord.com",
        "javascript:discord:",
        " discord://x",
        "--processStart",
        "discord://x y",
        "discord://x\" --processStart \"calc.exe",
        "discord://x\\",
        "discord://x\ny",
        "discord://x\0",
        "discord://\u{a0}x",
    ] {
        assert_eq!(home.link_args(&given(link)), None, "{link:?}");
    }
    assert_eq!(
        home.link_args(&given(&format!("discord://{}", "x".repeat(5000)))),
        None
    );
}

fn dll(magic: u16, signature: Option<&[u8]>) -> Vec<u8> {
    let directories = if magic == 0x20B { 112 } else { 96 };
    let optional = 0x80 + 24;
    let mut bytes = vec![0; 0x400];
    bytes[0x3C] = 0x80;
    bytes[optional..optional + 2].copy_from_slice(&magic.to_le_bytes());
    if let Some(signature) = signature {
        let entry = optional + directories + 32;
        let at = u32::try_from(bytes.len()).unwrap();
        let len = u32::try_from(signature.len()).unwrap();
        bytes[entry..entry + 4].copy_from_slice(&at.to_le_bytes());
        bytes[entry + 4..entry + 8].copy_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(signature);
    }
    bytes
}

#[test]
fn a_version_dll_is_foreign_unless_discord_signed_it() {
    let build = tempfile::tempdir().unwrap();
    assert!(!foreign_version_dll(build.path()));
    let path = build.path().join("version.dll");
    for (bytes, foreign) in [
        (dll(0x20B, Some(b"..Discord Inc.1..")), false),
        (dll(0x10B, Some(b"..Discord Inc.1..")), false),
        (dll(0x20B, Some(b"..Somebody Else..")), true),
        (dll(0x20B, None), true),
        ([dll(0x20B, None), b"Discord Inc.".to_vec()].concat(), true),
        (dll(0x999, Some(b"Discord Inc.")), true),
        (b"MZ".to_vec(), true),
        (Vec::new(), true),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert_eq!(foreign_version_dll(build.path()), foreign);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
