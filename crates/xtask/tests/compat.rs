use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_discovery::DiscordChannel;
use plumecord_update::{
    Channel, DISCORD_BUILDS, Decision, DiscordBuilds, InstallState, KeyChanges, Manifest,
    TrustStore, UpdateError, asset_name, decide, verify_manifest,
};
use semver::Version;
use tempfile::TempDir;
use xtask::XtaskError;
use xtask::compat::{Build, TABLES, compat};
use xtask::release::{build_manifest, write_manifest};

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
