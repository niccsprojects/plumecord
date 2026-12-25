use std::fs;
use std::path::{Path, PathBuf};

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::pinned::UNSET;
use plumecord_update::{APP_PACK, Channel, KeyChanges, KeyId, TrustStore, asset_name};
use xtask::XtaskError;
use xtask::publish::{bundle, serve, try_updates};
use xtask::release::{build_manifest, carry_keys, sign_manifest, write_manifest};
use xtask::runner::{attested, commit_of, only_carries_pins, take_signature};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct Key {
    pair: KeyPair,
    public: String,
}

fn key() -> Key {
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let public = pair.pk.to_base64();
    Key { pair, public }
}

fn store(keys: &[&Key]) -> TrustStore {
    TrustStore::from_public_keys(keys.iter().map(|key| &key.public)).unwrap()
}

fn made(dist: &Path, serial: u64, keys: KeyChanges) -> PathBuf {
    let (tree, release) = (dist.join("files"), dist.join("release"));
    fs::create_dir_all(&tree).unwrap();
    fs::create_dir_all(&release).unwrap();
    for (name, text) in [
        (
            "plumecord.exe",
            format!("MZ launcher {serial} reads {APP_PACK}"),
        ),
        ("discord-builds.json", "{}".to_owned()),
    ] {
        fs::write(tree.join(name), text).unwrap();
    }
    let version = format!("0.1.0-beta.{serial}").parse().unwrap();
    let manifest =
        build_manifest(&tree, Channel::Alpha, version, serial, Vec::new(), keys).unwrap();
    for entry in &manifest.files {
        let to = release.join(asset_name(&entry.path));
        fs::copy(tree.join(entry.path.as_str()), to).unwrap();
    }
    write_manifest(&release, &manifest).unwrap()
}

fn signature(manifest: &Path, by: &Key) -> String {
    let path = sign_manifest(manifest, &by.pair.sk).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_file(path).unwrap();
    text
}

fn adds(key: &Key) -> KeyChanges {
    KeyChanges {
        add: vec![key.public.clone()],
        revoke: Vec::new(),
    }
}

#[test]
fn every_release_names_the_ci_key_until_it_is_revoked() {
    let (ci, next) = (key(), key());
    let revoked = [ci.public.as_str()];
    let none = carry_keys(KeyChanges::default(), UNSET, &[]);
    assert_eq!(none, KeyChanges::default());
    let once = carry_keys(none, &ci.public, &[]);
    assert_eq!(once, adds(&ci));
    assert_eq!(carry_keys(once, &ci.public, &[]), adds(&ci));

    let wanted = KeyChanges {
        revoke: vec![KeyId::of(&ci.public)],
        ..adds(&next)
    };
    let keys = carry_keys(KeyChanges::default(), &next.public, &revoked);
    assert_eq!(keys, wanted);
    let keys = carry_keys(keys, &next.public, &revoked);
    assert_eq!(keys, wanted);
    assert!(only_carries_pins(&keys, &next.public, &revoked));
    assert!(!only_carries_pins(&keys, &next.public, &[]));
    let keys = carry_keys(KeyChanges::default(), &ci.public, &revoked);
    assert_eq!(keys.add, Vec::<String>::new());
}

#[test]
fn the_ci_key_signs_no_changes_to_the_keys() {
    let (main, ci, other) = (key(), key(), key());
    let trust = store(&[&main, &ci]);
    let mut both = adds(&ci);
    both.add.push(other.public.clone());
    let revokes = KeyChanges {
        add: Vec::new(),
        revoke: vec![KeyId::of(&main.public)],
    };
    assert!(only_carries_pins(&KeyChanges::default(), &ci.public, &[]));
    assert!(only_carries_pins(&adds(&ci), &ci.public, &[]));
    assert!(!only_carries_pins(&adds(&ci), UNSET, &[]));
    for keys in [adds(&other), both, revokes] {
        assert!(!only_carries_pins(&keys, &ci.public, &[]));
        let dir = tempfile::tempdir().unwrap();
        let manifest = made(dir.path(), 2, keys);
        let by_ci = signature(&manifest, &ci);
        assert!(take_signature(&manifest, &by_ci, &ci.public, &trust).is_err());
        assert!(!manifest.with_file_name("manifest.json.minisig").exists());
        let by_main = signature(&manifest, &main);
        let id = take_signature(&manifest, &by_main, &ci.public, &trust).unwrap();
        assert_eq!(id, KeyId::of(&main.public));
    }
}

#[test]
fn a_given_signature_has_to_fit_this_manifest() {
    let (main, ci, stranger) = (key(), key(), key());
    let trust = store(&[&main, &ci]);
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let manifest = made(one.path(), 2, KeyChanges::default());
    let other = made(two.path(), 3, KeyChanges::default());
    let right = signature(&manifest, &main);
    for wrong in [
        signature(&other, &main),
        signature(&manifest, &stranger),
        String::new(),
    ] {
        assert!(take_signature(&manifest, &wrong, &ci.public, &trust).is_err());
        assert!(!manifest.with_file_name("manifest.json.minisig").exists());
    }
    let pasted = right.replace('\n', "\r\n");
    take_signature(&manifest, &pasted, &ci.public, &trust).unwrap();
    let kept = fs::read_to_string(manifest.with_file_name("manifest.json.minisig")).unwrap();
    assert_eq!(kept.trim(), right.trim());
}

#[test]
fn an_install_takes_a_ci_release_only_after_one_that_named_the_key() {
    let (main, ci) = (key(), key());
    let (first, all) = (store(&[&main]), store(&[&main, &ci]));
    let dir = tempfile::tempdir().unwrap();
    let release = |name: &str, serial, keys, by: &Key| {
        let dist = dir.path().join(name);
        let manifest = made(&dist, serial, keys);
        sign_manifest(&manifest, &by.pair.sk).unwrap();
        dist
    };
    let old = release("old", 1, KeyChanges::default(), &main);
    let bridge = release("bridge", 2, adds(&ci), &main);
    let next = release("next", 3, adds(&ci), &ci);
    let after = release("after", 4, adds(&ci), &ci);
    let tries = |new: &Path, previous: &Path| {
        let bundle = bundle(new, b"script", &all).unwrap();
        let url = serve(&bundle).unwrap();
        let scratch = dir.path().join("check");
        try_updates(
            &bundle,
            &[previous.join("release")],
            &scratch,
            &url,
            &all,
            &first,
        )
    };
    tries(&bridge, &old).unwrap();
    tries(&next, &bridge).unwrap();
    tries(&after, &next).unwrap();
    let err = tries(&next, &old).unwrap_err().to_string();
    assert!(err.contains("untrusted key"), "{err}");

    let revokes = KeyChanges {
        add: Vec::new(),
        revoke: vec![KeyId::of(&ci.public)],
    };
    let clean = release("clean", 5, revokes, &main);
    let theirs = release("theirs", 6, KeyChanges::default(), &ci);
    tries(&clean, &after).unwrap();
    tries(&clean, &old).unwrap();
    let err = tries(&theirs, &clean).unwrap_err().to_string();
    assert!(err.contains("untrusted key"), "{err}");
}

#[test]
fn only_files_of_a_release_run_on_main_are_taken() {
    let good = format!(".github/workflows/release.yml workflow_dispatch main o/r {COMMIT}\n");
    let ask = |answer: String| {
        commit_of(7, "o/r", &mut |args| {
            assert_eq!(args[1], "repos/o/r/actions/runs/7");
            Ok(answer.clone())
        })
    };
    assert_eq!(ask(good.clone()).unwrap(), COMMIT);
    for (from, to) in [
        ("release.yml", "ci.yml"),
        ("workflow_dispatch", "pull_request"),
        (" main ", " other "),
        ("o/r", "fork/r"),
        (COMMIT, "main"),
    ] {
        assert!(ask(good.replace(from, to)).is_err(), "{to}");
    }
    let mut asked = Vec::new();
    attested(Path::new("file"), COMMIT, "o/r", &mut |args| {
        asked = args.to_vec();
        Ok(String::new())
    })
    .unwrap();
    let asked = asked.join(" ");
    for part in [
        "--signer-workflow o/r/.github/workflows/release.yml",
        "--source-ref refs/heads/main",
        &format!("--source-digest {COMMIT}"),
        "--deny-self-hosted-runners",
    ] {
        assert!(asked.contains(part), "{part}");
    }
    let refused = attested(Path::new("file"), COMMIT, "o/r", &mut |_| {
        Err(XtaskError::Build("no attestation".to_owned()))
    });
    assert!(refused.is_err());
}
