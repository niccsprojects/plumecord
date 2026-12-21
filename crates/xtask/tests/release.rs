use std::fs;
use std::path::Path;

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::{
    Channel, Decision, InstallState, KeyChanges, KeyId, Sha256Hex, TrustStore, asset_name, decide,
    verify_manifest,
};
use semver::Version;
use xtask::XtaskError;
use xtask::release::{
    build_manifest, build_setup, key_changes, keygen, review, sign_manifest, summary,
    verify_signed, write_manifest,
};

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

#[test]
fn manifest_sign_verify_round_trip() {
    let dist = tempfile::tempdir().unwrap();
    write(dist.path(), "plumecord.dll", b"dll bytes");
    write(dist.path(), "assets/b.txt", b"b");
    write(dist.path(), "assets/a.txt", b"a");
    write(dist.path(), "manifest.json.minisig", b"stale");

    let manifest = build_manifest(
        dist.path(),
        Channel::Stable,
        Version::new(1, 2, 3),
        7,
        vec![Version::new(1, 0, 0)],
        KeyChanges::default(),
    )
    .unwrap();
    let paths: Vec<_> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["assets/a.txt", "assets/b.txt", "plumecord.dll"]);
    assert_eq!(manifest.files[2].sha256, Sha256Hex::of(b"dll bytes"));
    assert_eq!(manifest.files[2].size, 9);
    assert_eq!((manifest.schema, manifest.serial), (1, 7));
    assert!(manifest.keys.add.is_empty() && manifest.keys.revoke.is_empty());

    let path = write_manifest(dist.path(), &manifest).unwrap();
    assert_eq!(path, dist.path().join("manifest.json"));

    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let sig_path = sign_manifest(&path, &pair.sk).unwrap();
    assert_eq!(sig_path, dist.path().join("manifest.json.minisig"));

    let store = TrustStore::from_public_keys([pair.pk.to_base64()]).unwrap();
    let verified = verify_manifest(
        &fs::read(&path).unwrap(),
        &fs::read_to_string(&sig_path).unwrap(),
        &store,
    )
    .unwrap();
    assert_eq!(verified.manifest(), &manifest);
    verify_signed(&path, &store).unwrap();
    assert!(verify_signed(&path, &TrustStore::default()).is_err());

    let again = build_manifest(
        dist.path(),
        Channel::Stable,
        Version::new(1, 2, 3),
        7,
        vec![Version::new(1, 0, 0)],
        KeyChanges::default(),
    )
    .unwrap();
    assert_eq!(again, manifest);
}

#[test]
fn manifest_rejects_unsafe_path_naming_it() {
    let dist = tempfile::tempdir().unwrap();
    write(dist.path(), "ok.txt", b"x");
    write(dist.path(), "COM\u{b9}.txt", b"x");
    let err = build_manifest(
        dist.path(),
        Channel::Alpha,
        Version::new(0, 1, 0),
        1,
        vec![],
        KeyChanges::default(),
    )
    .unwrap_err();
    assert!(
        matches!(&err, XtaskError::UnsafePath(p) if p == "COM\u{b9}.txt"),
        "{err}"
    );
}

#[test]
fn keygen_refuses_repo_dir() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("keys-must-not-exist");
    let err = keygen(&dir, "a", "b").unwrap_err();
    assert!(matches!(err, XtaskError::InsideRepo(_)), "{err}");
    assert!(!dir.exists());
}

#[test]
fn keygen_writes_pairs_and_refuses_overwrite_or_empty_password() {
    let out = tempfile::tempdir().unwrap();
    let dir = out.path().join("keys");
    assert!(matches!(
        keygen(&dir, "", "b"),
        Err(XtaskError::EmptyPassword)
    ));
    assert!(!dir.exists());

    let keys = keygen(&dir, "primary pw", "backup pw").unwrap();
    for name in ["primary.key", "primary.pub", "backup.key", "backup.pub"] {
        assert!(dir.join(name).is_file(), "{name}");
    }
    assert_ne!(keys.primary, keys.backup);
    assert!(keys.primary.starts_with("RW"));
    let on_disk = minisign::PublicKey::from_file(dir.join("primary.pub")).unwrap();
    assert_eq!(on_disk.to_base64(), keys.primary);
    let sk =
        minisign::SecretKey::from_file(dir.join("backup.key"), Some("backup pw".into())).unwrap();
    assert_eq!(
        minisign::PublicKey::from_secret_key(&sk)
            .unwrap()
            .to_base64(),
        keys.backup
    );
    assert!(matches!(
        keygen(&dir, "x", "y"),
        Err(XtaskError::WouldOverwrite(_))
    ));
}

#[test]
fn manifest_key_changes_round_trip() {
    let keys = tempfile::tempdir().unwrap();
    let dist = tempfile::tempdir().unwrap();
    write(dist.path(), "a.txt", b"a");
    let signer = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let added = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let revoked = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let add_file = keys.path().join("add.pub");
    let revoke_file = keys.path().join("revoke.pub");
    fs::write(&add_file, added.pk.to_box().unwrap().to_bytes()).unwrap();
    fs::write(&revoke_file, revoked.pk.to_box().unwrap().to_bytes()).unwrap();

    let changes = key_changes(&[add_file], std::slice::from_ref(&revoke_file)).unwrap();
    assert_eq!(changes.add, [added.pk.to_base64()]);
    assert_eq!(changes.revoke, [KeyId::of(&revoked.pk.to_base64())]);

    let manifest = build_manifest(
        dist.path(),
        Channel::Beta,
        Version::new(2, 0, 0),
        3,
        vec![],
        changes.clone(),
    )
    .unwrap();
    let path = write_manifest(dist.path(), &manifest).unwrap();
    let sig = sign_manifest(&path, &signer.sk).unwrap();
    let store = TrustStore::from_public_keys([signer.pk.to_base64()]).unwrap();
    let verified = verify_manifest(
        &fs::read(&path).unwrap(),
        &fs::read_to_string(sig).unwrap(),
        &store,
    )
    .unwrap();
    assert_eq!(verified.manifest().keys, changes);

    fs::write(&revoke_file, b"not a key").unwrap();
    assert!(key_changes(&[], &[revoke_file]).is_err());
}

#[test]
fn the_setup_carries_a_signed_beta_release_an_alpha_install_admits() {
    let dist = tempfile::tempdir().unwrap();
    let (files, release) = (dist.path().join("files"), dist.path().join("release"));
    write(&files, "plumecord.exe", b"MZ launcher");
    write(&files, "plumecord.dll", b"MZ loader");
    write(&files, "plugins/no-ads.wasm", b"wasm");
    let version: Version = "0.1.0-beta.1".parse().unwrap();
    let manifest = build_manifest(
        &files,
        Channel::Alpha,
        version.clone(),
        52,
        Vec::new(),
        KeyChanges::default(),
    )
    .unwrap();
    fs::create_dir_all(&release).unwrap();
    for entry in &manifest.files {
        let bytes = fs::read(files.join(entry.path.as_str())).unwrap();
        fs::write(release.join(asset_name(&entry.path)), bytes).unwrap();
    }
    let path = write_manifest(&release, &manifest).unwrap();
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let store = TrustStore::from_public_keys([pair.pk.to_base64()]).unwrap();
    let out = dist.path().join("Plumecord-Setup.exe");
    assert!(build_setup(&release, &out, &store).is_err());
    sign_manifest(&path, &pair.sk).unwrap();
    assert!(build_setup(&release, &out, &TrustStore::default()).is_err());
    build_setup(&release, &out, &store).unwrap();

    let setup = fs::read(&out).unwrap();
    assert!(setup.starts_with(b"MZ launcher"));
    let assets = plumecord_update::setup::unpack(&setup).unwrap();
    let names: Vec<&str> = assets.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "manifest.json",
            "manifest.json.minisig",
            "plugins_2Fno-ads.wasm",
            "plumecord.dll",
            "plumecord.exe"
        ]
    );
    let verified = verify_manifest(
        &assets["manifest.json"],
        std::str::from_utf8(&assets["manifest.json.minisig"]).unwrap(),
        &store,
    )
    .unwrap();
    let installed = InstallState {
        serial: 51,
        version: "0.1.0-alpha.51".parse().unwrap(),
        channel: Channel::Alpha,
        trust: store,
        files: std::collections::BTreeMap::new(),
    };
    let Ok(Decision::Update { to, .. }) = decide(&verified, &installed) else {
        panic!("an alpha install refused the beta release");
    };
    assert_eq!(to, version);

    fs::write(release.join("plumecord.dll"), b"MZ other").unwrap();
    assert!(build_setup(&release, &out, &installed.trust).is_err());
}

#[test]
fn signing_reviews_every_asset_and_names_key_changes() {
    let dist = tempfile::tempdir().unwrap();
    let (files, release) = (dist.path().join("files"), dist.path().join("release"));
    write(&files, "plumecord.exe", b"MZ launcher");
    write(&files, "plugins/a.wasm", b"wasm");
    let added = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let revoked = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let revoked = KeyId::of(&revoked.pk.to_base64());
    let mut manifest = build_manifest(
        &files,
        Channel::Alpha,
        "0.1.0-beta.14".parse().unwrap(),
        66,
        Vec::new(),
        KeyChanges::default(),
    )
    .unwrap();
    fs::create_dir_all(&release).unwrap();
    let path = write_manifest(&release, &manifest).unwrap();
    assert!(review(&path).is_err(), "assets are missing");
    write(&release, "plumecord.exe", b"MZ launcher");
    write(&release, &asset_name(&manifest.files[0].path), b"wasm");
    let text = summary(&review(&path).unwrap());
    assert!(
        text.contains("0.1.0-beta.14") && text.contains("66"),
        "{text}"
    );
    assert!(text.contains("no changes"), "{text}");

    manifest.keys = KeyChanges {
        add: vec![added.pk.to_base64()],
        revoke: vec![revoked.clone()],
    };
    write_manifest(&release, &manifest).unwrap();
    let text = summary(&review(&path).unwrap());
    assert!(
        text.contains(&format!("ADDS KEY    {}", KeyId::of(&added.pk.to_base64()))),
        "{text}"
    );
    assert!(text.contains(&format!("REVOKES KEY {revoked}")), "{text}");

    write(&release, "stray.dll", b"MZ");
    assert!(review(&path).unwrap_err().to_string().contains("stray.dll"));
    fs::remove_file(release.join("stray.dll")).unwrap();
    write(&release, "plumecord.exe", b"MZ swapped!");
    assert!(
        review(&path)
            .unwrap_err()
            .to_string()
            .contains("plumecord.exe")
    );
}
