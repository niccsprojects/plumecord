use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use clap::Parser;
use minisign::{KeyAlgorithm, KeyPair};
use plumecord_discovery::DiscordChannel;
use plumecord_discovery::hold::{self, Inputs, Latest, Verdict};
use plumecord_update::{
    Channel, DISCORD_BUILDS, Decision, DiscordBuilds, InstallState, KeyChanges, Manifest,
    TrustStore, UpdateError, asset_name, decide, verify_manifest,
};
use semver::Version;
use tempfile::TempDir;
use xtask::compat::{Build, TABLES, check_result, compat, ship_located, table_source};
use xtask::discord::{Verdict as PipelineVerdict, passed_unchanged, section};
use xtask::release::{build_manifest, write_manifest};
use xtask::{Cli, Command, XtaskError};

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

fn sign(manifest: &Path, pair: &KeyPair) {
    let bytes = fs::read(manifest).unwrap();
    let signature = minisign::sign(None, &pair.sk, Cursor::new(bytes), None, None).unwrap();
    let mut name = manifest.as_os_str().to_owned();
    name.push(".minisig");
    fs::write(PathBuf::from(name), signature.into_string()).unwrap();
}

struct Fixture {
    dir: TempDir,
    pair: KeyPair,
    trust: TrustStore,
    ships: bool,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        fs::create_dir_all(files.join("plugins")).unwrap();
        fs::write(files.join("plumecord.exe"), b"published launcher").unwrap();
        fs::write(files.join("plumecord.dll"), b"published engine").unwrap();
        fs::write(files.join("plugins/no-telemetry.wasm"), b"plugin").unwrap();
        let builds = DiscordBuilds {
            stable: vec![version("2.0.101652")],
            ..DiscordBuilds::default()
        };
        fs::write(files.join(DISCORD_BUILDS), builds.to_json()).unwrap();
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let next_key = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let manifest = build_manifest(
            &files,
            Channel::Beta,
            version("0.1.0-beta.2"),
            9,
            vec![version("0.1.0-beta.3")],
            KeyChanges {
                add: vec![next_key.pk.to_base64()],
                revoke: Vec::new(),
            },
        )
        .unwrap();
        let release = dir.path().join("release");
        fs::create_dir_all(&release).unwrap();
        for entry in &manifest.files {
            let installed: PathBuf = entry.path.as_str().split('/').collect();
            fs::copy(files.join(installed), release.join(asset_name(&entry.path))).unwrap();
        }
        sign(&write_manifest(&release, &manifest).unwrap(), &pair);
        let exes = dir.path().join("exes");
        fs::create_dir_all(&exes).unwrap();
        fs::write(exes.join("Discord.exe"), b"good build").unwrap();
        fs::write(exes.join("DiscordPTB.exe"), b"bad build").unwrap();
        fs::write(exes.join("DiscordCanary.exe"), b"good canary").unwrap();
        let trust = TrustStore::from_public_keys([pair.pk.to_base64()]).unwrap();
        Self {
            dir,
            pair,
            trust,
            ships: false,
        }
    }

    fn release(&self) -> PathBuf {
        self.dir.path().join("release")
    }

    fn out(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).join("release")
    }

    fn build(&self, channel: DiscordChannel, number: &str, exe: &str) -> Build {
        Build {
            channel,
            version: version(number),
            exe: self.dir.path().join("exes").join(exe),
        }
    }

    fn stable(&self) -> Build {
        self.build(DiscordChannel::Stable, "2.0.101989", "Discord.exe")
    }

    fn run(
        &self,
        from: &Path,
        builds: &[Build],
        out: &Path,
    ) -> Result<(xtask::discord::Next, Manifest), XtaskError> {
        let tables = out.with_file_name(TABLES);
        compat(
            from,
            builds,
            out,
            &tables,
            &self.trust,
            &mut |launcher, build| {
                assert_eq!(fs::read(launcher).unwrap(), b"published launcher");
                let bytes = fs::read(&build.exe).unwrap();
                if self.ships {
                    fs::create_dir_all(&tables).unwrap();
                    fs::write(tables.join(format!("{}.json", build.version)), &bytes).unwrap();
                }
                Ok(if bytes.starts_with(b"bad") {
                    vec!["http transport".to_owned()]
                } else {
                    Vec::new()
                })
            },
        )
    }
}

fn manifest_at(dir: &Path) -> Manifest {
    serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
}

#[test]
fn refuses_when_a_critical_locator_misses_and_writes_nothing() {
    let fixture = Fixture::new();
    let out = fixture.out("compat");
    let bad = fixture.build(DiscordChannel::Ptb, "2.0.101966", "DiscordPTB.exe");
    let Err(XtaskError::Discord(why)) =
        fixture.run(&fixture.release(), &[fixture.stable(), bad], &out)
    else {
        panic!("a critical miss must refuse");
    };
    assert!(
        why.contains("Discord ptb 2.0.101966: http transport"),
        "{why}"
    );
    assert!(!why.contains("stable"), "{why}");
    assert!(!out.exists());
}

#[test]
fn reuses_every_asset_and_moves_serial_and_version_forward() {
    let fixture = Fixture::new();
    let out = fixture.out("compat");
    let (next, manifest) = fixture
        .run(&fixture.release(), &[fixture.stable()], &out)
        .unwrap();
    let old = manifest_at(&fixture.release());
    assert_eq!(manifest, manifest_at(&out));
    assert_eq!(next.serial, 10);
    assert_eq!(manifest.serial, 10);
    assert_eq!(manifest.version, version("0.1.0-beta.2+compat.10"));
    assert_eq!(next.tag, "v0.1.0-beta.2+compat.10");
    assert!(manifest.version > old.version);
    assert!(manifest.version < version("0.1.0-beta.3"));
    assert_eq!(manifest.channel, old.channel);
    assert_eq!(manifest.keys, old.keys);
    assert_eq!(manifest.downgrade_allowed_from, old.downgrade_allowed_from);
    assert_eq!(manifest.files.len(), old.files.len());
    for (before, after) in old.files.iter().zip(&manifest.files) {
        assert_eq!(before.path, after.path);
        let name = asset_name(&after.path);
        let written = fs::read(out.join(&name)).unwrap();
        if after.path.as_str() == DISCORD_BUILDS {
            assert_ne!(before.sha256, after.sha256);
            let builds: DiscordBuilds = serde_json::from_slice(&written).unwrap();
            assert_eq!(
                builds.stable,
                [version("2.0.101652"), version("2.0.101989")]
            );
        } else {
            assert_eq!(before, after);
            assert_eq!(written, fs::read(fixture.release().join(&name)).unwrap());
        }
    }
    let names = fs::read_dir(&out).unwrap().count();
    assert_eq!(names, manifest.files.len() + 1);

    sign(&out.join("manifest.json"), &fixture.pair);
    let canary = fixture.build(DiscordChannel::Canary, "2.0.102028", "DiscordCanary.exe");
    let again = fixture.out("again");
    let (_, later) = fixture
        .run(&out, &[fixture.stable(), canary], &again)
        .unwrap();
    assert_eq!(later.serial, 11);
    assert_eq!(later.version, version("0.1.0-beta.2+compat.11"));
    assert!(later.version > manifest.version);
    let builds: DiscordBuilds =
        serde_json::from_slice(&fs::read(again.join(DISCORD_BUILDS)).unwrap()).unwrap();
    assert_eq!(
        builds.stable,
        [version("2.0.101652"), version("2.0.101989")]
    );
    assert_eq!(builds.canary, [version("2.0.102028")]);
}

#[test]
fn what_the_launcher_located_ships_once_and_stays() {
    let mut fixture = Fixture::new();
    fixture.ships = true;
    let first = fixture.out("compat");
    let (_, manifest) = fixture
        .run(&fixture.release(), &[fixture.stable()], &first)
        .unwrap();
    let tables = |manifest: &Manifest| -> Vec<String> {
        manifest
            .files
            .iter()
            .map(|entry| entry.path.as_str().to_owned())
            .filter(|path| path.starts_with(TABLES))
            .collect()
    };
    assert_eq!(tables(&manifest), ["locations/2.0.101989.json"]);
    let shipped = first.join(asset_name(&"locations/2.0.101989.json".parse().unwrap()));
    assert_eq!(fs::read(&shipped).unwrap(), b"good build");

    sign(&first.join("manifest.json"), &fixture.pair);
    let canary = fixture.build(DiscordChannel::Canary, "2.0.102028", "DiscordCanary.exe");
    let again = fixture.out("again");
    let (_, later) = fixture.run(&first, &[canary], &again).unwrap();
    assert_eq!(
        tables(&later),
        ["locations/2.0.101989.json", "locations/2.0.102028.json"]
    );
    assert_eq!(
        fs::read(again.join(shipped.file_name().unwrap())).unwrap(),
        b"good build"
    );
}

#[test]
fn an_install_at_the_previous_serial_takes_it_and_fetches_only_the_list() {
    let fixture = Fixture::new();
    let out = fixture.out("compat");
    fixture
        .run(&fixture.release(), &[fixture.stable()], &out)
        .unwrap();
    sign(&out.join("manifest.json"), &fixture.pair);
    let old = manifest_at(&fixture.release());
    let state = InstallState {
        serial: old.serial,
        version: old.version.clone(),
        channel: old.channel,
        trust: TrustStore::from_public_keys([fixture.pair.pk.to_base64()]).unwrap(),
        files: old
            .files
            .iter()
            .map(|entry| (entry.path.clone(), entry.sha256.clone()))
            .collect::<BTreeMap<_, _>>(),
    };
    let json = fs::read(out.join("manifest.json")).unwrap();
    let minisig = fs::read_to_string(out.join("manifest.json.minisig")).unwrap();
    let verified = verify_manifest(&json, &minisig, &state.trust).unwrap();
    let Decision::Update { to, changed } = decide(&verified, &state).unwrap() else {
        panic!("a compat release is an update");
    };
    assert_eq!(to, version("0.1.0-beta.2+compat.10"));
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].path.as_str(), DISCORD_BUILDS);

    let manifest = verified.manifest();
    let next = InstallState {
        serial: manifest.serial,
        version: manifest.version.clone(),
        files: manifest
            .files
            .iter()
            .map(|entry| (entry.path.clone(), entry.sha256.clone()))
            .collect(),
        ..state
    };
    let list =
        DiscordBuilds::installed(&next, &fs::read(out.join(DISCORD_BUILDS)).unwrap()).unwrap();
    assert!(list.stable.contains(&version("2.0.101989")));
    assert!(matches!(
        decide(&verified, &next),
        Err(UpdateError::ReplayedSerial { seen: 10, got: 10 })
    ));
}

#[test]
fn the_hold_starts_the_new_build_once_the_release_lists_it() {
    let fixture = Fixture::new();
    let out = fixture.out("compat");
    fixture
        .run(&fixture.release(), &[fixture.stable()], &out)
        .unwrap();
    let list = |dir: &Path| -> Vec<Version> {
        serde_json::from_slice::<DiscordBuilds>(&fs::read(dir.join(DISCORD_BUILDS)).unwrap())
            .unwrap()
            .stable
    };
    let installed = [version("2.0.101652"), version("2.0.101989")];
    let latest = Latest {
        version: version("2.0.101989"),
        checked_at: 0,
    };
    let plan = |supported: &[Version], next: &Version| {
        hold::plan(&Inputs {
            enabled: true,
            expired: false,
            next,
            installed: &installed,
            supported,
            latest: Some(&latest),
            moved_off: None,
        })
    };
    let (before, after) = (list(&fixture.release()), list(&out));
    let held = plan(&before, &installed[1]);
    assert_eq!(held.verdict, Verdict::Holding);
    assert_eq!(held.start, installed[0]);
    assert_eq!(plan(&after, &installed[1]).start, installed[1]);
    let waiting = plan(&after, &installed[0]);
    assert_eq!(waiting.verdict, Verdict::Supported);
    assert_eq!(waiting.start, installed[0]);
}

#[test]
fn refuses_a_tampered_or_untrusted_release_and_nothing_new() {
    let fixture = Fixture::new();
    let out = fixture.out("compat");
    let listed = fixture.build(DiscordChannel::Stable, "2.0.101652", "Discord.exe");
    assert!(fixture.run(&fixture.release(), &[listed], &out).is_err());
    assert!(
        fixture
            .run(&fixture.release(), &[fixture.stable()], &fixture.release())
            .is_err()
    );
    assert!(
        fixture
            .run(
                &fixture.release(),
                &[fixture.stable()],
                &fixture.release().join("nested")
            )
            .is_err()
    );
    let stranger = Fixture::new();
    assert!(
        compat(
            &stranger.release(),
            &[fixture.stable()],
            &out,
            &out.with_file_name(TABLES),
            &fixture.trust,
            &mut |_, _| panic!("an untrusted release is never checked")
        )
        .is_err()
    );
    fs::write(fixture.release().join("plumecord.dll"), b"swapped engine").unwrap();
    assert!(
        compat(
            &fixture.release(),
            &[fixture.stable()],
            &out,
            &out.with_file_name(TABLES),
            &fixture.trust,
            &mut |_, _| panic!("a tampered release is never checked")
        )
        .is_err()
    );
    assert!(!out.exists());
}

#[test]
fn reads_the_launcher_check() {
    assert_eq!(check_result(Some(0), ""), Vec::<String>::new());
    assert_eq!(
        check_result(Some(3), "http transport\r\ngpui builders\n"),
        ["http transport", "gpui builders"]
    );
    assert_eq!(check_result(Some(3), "").len(), 1);
    assert_eq!(check_result(None, "").len(), 1);
    assert_eq!(check_result(Some(101), "panicked").len(), 1);
}

#[test]
fn parses_the_compat_command() {
    let cli = Cli::try_parse_from([
        "xtask",
        "compat",
        "--from",
        "dist/release",
        "--exe",
        "stable=2.0.101989=C:\\work\\a=b\\Discord.exe",
        "--exe",
        "canary=2.0.102028=D:\\DiscordCanary.exe",
    ])
    .unwrap();
    let Command::Compat(args) = cli.command else {
        panic!("compat parses as compat");
    };
    assert_eq!(args.from, Path::new("dist/release"));
    assert_eq!(args.out, None);
    assert_eq!(args.exes[0].channel, DiscordChannel::Stable);
    assert_eq!(args.exes[0].version, version("2.0.101989"));
    assert_eq!(args.exes[0].exe, Path::new("C:\\work\\a=b\\Discord.exe"));
    assert_eq!(args.exes[1].channel, DiscordChannel::Canary);
    for bad in [
        "stable=2.0.101989",
        "beta=2.0.1=x.exe",
        "stable=two=x.exe",
        "stable=2.0.1=",
    ] {
        assert!(
            Cli::try_parse_from(["xtask", "compat", "--from", "r", "--exe", bad]).is_err(),
            "{bad}"
        );
    }
    assert!(Cli::try_parse_from(["xtask", "compat"]).is_err());
}

#[test]
fn the_pipeline_reports_a_release_without_a_rebuild() {
    let scan = passed_unchanged();
    assert!(scan.passes());
    let text = section(
        "Discord stable 2.0.101989",
        PipelineVerdict::Publish,
        Some(&scan),
        None,
    );
    assert!(text.contains("| published launcher check | ok |"), "{text}");
    assert!(!text.contains("Feature locators"), "{text}");
}

#[test]
fn a_typed_version_must_be_the_one_in_the_exe() {
    use xtask::compat::check_typed_version;

    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("Discord.exe");
    let mut image = vec![0u8; 0x400];
    image[0x200..0x208].copy_from_slice(b".rsrc\0\0\0");
    image[0x210..0x214].copy_from_slice(&0x100u32.to_le_bytes());
    image[0x214..0x218].copy_from_slice(&0x300u32.to_le_bytes());
    let text: Vec<u8> = "ProductVersion\0\u{0}2.0.101989\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    image[0x340..0x340 + text.len()].copy_from_slice(&text);
    std::fs::write(&exe, &image).unwrap();
    let typed = |version: &str| {
        check_typed_version(&Build {
            channel: DiscordChannel::Stable,
            version: version.parse().unwrap(),
            exe: exe.clone(),
        })
    };
    typed("2.0.101989").unwrap();
    let err = typed("2.0.999999").unwrap_err().to_string();
    assert!(
        err.contains("is Discord 2.0.101989, not 2.0.999999"),
        "{err}"
    );
    std::fs::write(&exe, b"MZ").unwrap();
    assert!(typed("2.0.101989").is_err());
}

#[test]
fn locations_name_the_locators_that_found_them() {
    let table = br#"{"saved":{"key":"0c4f:21ef73b8-d64eaf4b2a2d67bb","results":{}},"checks":{}}"#;
    assert_eq!(table_source(table).as_deref(), Some("0c4f"));
    assert_eq!(table_source(b"good build"), None);
    assert_eq!(table_source(br#"{"saved":{"key":"0c4f"}}"#), None);
}

#[test]
fn a_release_without_locations_gets_none_added() {
    let fixture = Fixture::new();
    let tables = fixture.out(TABLES);
    let mut sigscan = None;
    ship_located(
        &mut sigscan,
        &fixture.release(),
        &fixture.stable().exe,
        &tables,
    )
    .unwrap();
    assert!(sigscan.is_none() && !tables.exists());
}
