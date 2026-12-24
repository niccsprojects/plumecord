use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use plumecord_discovery::DiscordChannel;
use plumecord_discovery::compat::{BuildStamp, CompatCache};
use plumecord_discovery::handover::{Home, foreign_version_dll, used};
use plumecord_discovery::startup::{
    APPROVED_KEY, RUN_KEY, Registry, Value, turn_off_discord_startup,
};
use semver::Version;
use tempfile::TempDir;

#[derive(Default)]
struct Fake(RefCell<BTreeMap<(String, String), Value>>);

impl Registry for Fake {
    fn get(&self, key: &str, name: &str) -> Option<Value> {
        self.0
            .borrow()
            .get(&(key.to_owned(), name.to_owned()))
            .cloned()
    }

    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        self.0
            .borrow_mut()
            .insert((key.to_owned(), name.to_owned()), value.clone());
        Ok(())
    }

    fn delete(&self, key: &str, name: &str) -> io::Result<()> {
        self.0
            .borrow_mut()
            .remove(&(key.to_owned(), name.to_owned()));
        Ok(())
    }

    fn delete_key(&self, _key: &str) -> io::Result<()> {
        Ok(())
    }
}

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

fn cache(channels: &[DiscordChannel]) -> CompatCache {
    let stamp = BuildStamp {
        version: Version::new(2, 0, 102_170),
        exe_len: 1,
        exe_modified_ns: 1,
        engine: "test".to_owned(),
    };
    channels
        .iter()
        .fold(CompatCache::default(), |cache, &channel| {
            cache.provisional(channel, &stamp).unwrap()
        })
}

fn stable(pc: &TempDir) -> (PathBuf, Home) {
    let root = old_app(pc.path(), "Discord", "Discord.exe");
    let home = used(pc.path(), Some(&root), &CompatCache::default()).unwrap();
    (root, home)
}

#[test]
fn stable_counts_as_used_once_plumecord_ran_there() {
    use DiscordChannel::{Canary, Ptb, Stable};

    let pc = tempfile::tempdir().unwrap();
    let stable = old_app(pc.path(), "Discord", "Discord.exe");
    let canary = old_app(pc.path(), "DiscordCanary", "DiscordCanary.exe");
    old_app(pc.path(), "DiscordPTB", "DiscordPTB.exe");
    let channel = |chosen: Option<&Path>, seen: &[DiscordChannel]| {
        used(pc.path(), chosen, &cache(seen)).map(|home| home.channel)
    };
    assert_eq!(channel(None, &[]), None);
    assert_eq!(channel(None, &[Canary]), Some(Canary));
    assert_eq!(channel(None, &[Ptb, Canary]), Some(Ptb));
    assert_eq!(channel(None, &[Canary, Stable]), Some(Stable));
    assert_eq!(channel(Some(&stable), &[Canary]), Some(Stable));
    assert_eq!(channel(Some(&canary), &[Stable]), Some(Canary));
    let build = canary.join("phoenix-2.0.102201");
    assert_eq!(channel(Some(&build), &[Stable]), Some(Canary));
    fs::remove_file(stable.join("Discord.exe")).unwrap();
    assert_eq!(channel(None, &[Stable, Canary]), Some(Canary));
    assert_eq!(channel(None, &[Stable]), None);
}

#[test]
fn only_a_plain_choice_of_the_old_app_counts() {
    let pc = tempfile::tempdir().unwrap();
    let (root, home) = stable(&pc);
    for text in [
        "distribution = \"app\"",
        "distribution=\"app\"\r\n",
        "# note\n\nphoenix_retry = \"requested\"\n  distribution = \"app\"  \n",
    ] {
        choose(&root, text);
        assert!(home.on_old_app(), "{text:?}");
    }
    for text in [
        "",
        "distribution = \"phoenix\"\n",
        "distribution = app\n",
        "distribution = \"App\"\n",
        "distribution = \"app\"\ndistribution = \"app\"\n",
        "distribution = \"app\"\ndistribution = \"phoenix\"\n",
        "[launcher]\ndistribution = \"app\"\n",
        "distribution = \"app\"\ngarbage\n",
        "\u{feff}distribution = \"app\"\n",
    ] {
        choose(&root, text);
        assert!(!home.on_old_app(), "{text:?}");
    }
    choose(
        &root,
        &format!("distribution = \"app\"\n#{}", "x".repeat(5000)),
    );
    assert!(!home.on_old_app());
    fs::write(root.join("launcher_settings.toml"), b"\xff\xfe").unwrap();
    assert!(!home.on_old_app());
    fs::remove_file(root.join("launcher_settings.toml")).unwrap();
    assert!(!home.on_old_app());
}

#[test]
fn an_old_app_that_is_gone_is_not_started() {
    let pc = tempfile::tempdir().unwrap();
    let (root, home) = stable(&pc);
    assert!(home.on_old_app());
    fs::remove_dir_all(root.join("app-1.0.9275")).unwrap();
    assert!(!home.on_old_app());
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

#[test]
fn other_arguments_are_no_link() {
    let pc = tempfile::tempdir().unwrap();
    let (_, home) = stable(&pc);
    let link = "discord://x";
    for given in [
        &[][..],
        &[link],
        &["--url", "--", link],
        &["--", "--url", link],
        &["--", "--url", "--", link, "--more"],
        &["--", "--more", "--", link],
    ] {
        let given: Vec<OsString> = given.iter().map(OsString::from).collect();
        assert_eq!(home.link_args(&given), None, "{given:?}");
    }
}

#[test]
fn a_launcher_discord_would_not_give_links_gets_none() {
    let pc = tempfile::tempdir().unwrap();
    let (root, home) = stable(&pc);
    let given = ["--", "--url", "--", "discord://x"].map(OsString::from);
    for (launcher, takes) in [
        ("discord-launcher-capability-version=2;", true),
        ("discord-launcher-capability-version=11;", true),
        ("discord-launcher-capability-version=1;", false),
        ("discord-launcher-capability-version=2", false),
        ("discord-launcher-capability-version=;", false),
        ("MZ", false),
    ] {
        fs::write(root.join("Discord.exe"), launcher).unwrap();
        assert_eq!(home.link_args(&given).is_some(), takes, "{launcher}");
    }
}

#[test]
fn sign_in_starts_the_old_app_only_after_our_button() {
    let pc = tempfile::tempdir().unwrap();
    let (_, home) = stable(&pc);
    let ours = pc.path().join("Plumecord");
    fs::create_dir_all(&ours).unwrap();
    let run = |arguments: &str| {
        Value::Text(format!(
            "\"C:\\D\\Discord.exe\" --processStart Discord.exe {arguments}"
        ))
    };
    let expect = |forwarded: &str| {
        Some(
            [
                "--processStart",
                "Discord.exe",
                "--process-start-args",
                forwarded,
            ]
            .map(OsString::from)
            .to_vec(),
        )
    };
    let registry = Fake::default();
    assert_eq!(home.sign_in_args(&registry, &ours), None);
    registry.set(RUN_KEY, "Discord", &run("")).unwrap();
    assert_eq!(home.sign_in_args(&registry, &ours), None);
    let off = Value::Binary(vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    registry.set(APPROVED_KEY, "Discord", &off).unwrap();
    assert_eq!(home.sign_in_args(&registry, &ours), None);

    turn_off_discord_startup(&registry, "Discord", Duration::from_secs(9), Some(&ours)).unwrap();
    assert_eq!(
        home.sign_in_args(&registry, &ours),
        expect("--start-inactive")
    );
    registry
        .set(
            RUN_KEY,
            "Discord",
            &run("--process-start-args \"--start-inactive --start-minimized\""),
        )
        .unwrap();
    assert_eq!(
        home.sign_in_args(&registry, &ours),
        expect("--start-inactive --start-minimized")
    );

    let on_again = Value::Binary(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    registry.set(APPROVED_KEY, "Discord", &on_again).unwrap();
    assert_eq!(home.sign_in_args(&registry, &ours), None);
    turn_off_discord_startup(&registry, "Discord", Duration::from_secs(9), Some(&ours)).unwrap();
    registry.delete(RUN_KEY, "Discord").unwrap();
    assert_eq!(home.sign_in_args(&registry, &ours), None);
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
