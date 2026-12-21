use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use minisign::{KeyAlgorithm, KeyPair, SecretKey};
use plumecord_update::{
    Channel, FileEntry, KeyChanges, KeyId, Manifest, SafePath, Sha256Hex, TrustStore, TrustedKey,
    asset_name, verify_file, verify_manifest,
};
use semver::Version;

use crate::sunbird::io_err;
use crate::{KeygenArgs, ManifestArgs, SetupArgs, SignArgs, XtaskError};

const MANIFEST_NAME: &str = "manifest.json";
const SIGNATURE_NAME: &str = "manifest.json.minisig";
const LAUNCHER: &str = "plumecord.exe";
pub const SETUP_NAME: &str = "Plumecord-Setup.exe";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedKeys {
    pub primary: String,
    pub backup: String,
    pub primary_id: KeyId,
    pub backup_id: KeyId,
}

fn trusted_from_file(path: &Path) -> Result<TrustedKey, XtaskError> {
    let base64 = minisign::PublicKey::from_file(path)?.to_base64();
    TrustedKey::new(&base64).map_err(|e| XtaskError::BadKey(format!("{}: {e}", path.display())))
}

pub fn key_changes(add: &[PathBuf], revoke: &[PathBuf]) -> Result<KeyChanges, XtaskError> {
    Ok(KeyChanges {
        add: add
            .iter()
            .map(|p| trusted_from_file(p).map(|k| k.public_key().to_owned()))
            .collect::<Result<_, _>>()?,
        revoke: revoke
            .iter()
            .map(|p| trusted_from_file(p).map(|k| k.id().clone()))
            .collect::<Result<_, _>>()?,
    })
}

fn is_manifest_artifact(name: &str) -> bool {
    name == MANIFEST_NAME || name.starts_with("manifest.json.")
}

fn collect(dir: &Path, prefix: &str, out: &mut Vec<FileEntry>) -> Result<(), XtaskError> {
    let listing = fs::read_dir(dir).map_err(io_err(dir.display().to_string()))?;
    for entry in listing {
        let entry = entry.map_err(io_err(dir.display().to_string()))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if prefix.is_empty() && is_manifest_artifact(&name) {
            continue;
        }
        let rel = format!("{prefix}{name}");
        let kind = entry.file_type().map_err(io_err(rel.clone()))?;
        if kind.is_dir() {
            SafePath::try_from(rel.clone()).map_err(|_| XtaskError::UnsafePath(rel.clone()))?;
            collect(&path, &format!("{rel}/"), out)?;
        } else if kind.is_file() {
            let safe =
                SafePath::try_from(rel.clone()).map_err(|_| XtaskError::UnsafePath(rel.clone()))?;
            let bytes = fs::read(&path).map_err(io_err(rel))?;
            out.push(FileEntry {
                path: safe,
                sha256: Sha256Hex::of(&bytes),
                size: bytes.len() as u64,
            });
        } else {
            return Err(XtaskError::UnsafePath(rel));
        }
    }
    Ok(())
}

pub fn build_manifest(
    dist: &Path,
    channel: Channel,
    version: Version,
    serial: u64,
    downgrade_from: Vec<Version>,
    keys: KeyChanges,
) -> Result<Manifest, XtaskError> {
    let mut files = Vec::new();
    collect(dist, "", &mut files)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut seen = std::collections::BTreeSet::new();
    if let Some(dup) = files
        .iter()
        .find(|f| !seen.insert(f.path.as_str().to_ascii_lowercase()))
    {
        return Err(XtaskError::DuplicatePath(dup.path.to_string()));
    }
    Ok(Manifest {
        schema: 1,
        channel,
        serial,
        version,
        files,
        downgrade_allowed_from: downgrade_from,
        keys,
    })
}

pub fn write_manifest(dist: &Path, manifest: &Manifest) -> Result<PathBuf, XtaskError> {
    let path = dist.join(MANIFEST_NAME);
    let mut json = serde_json::to_vec_pretty(manifest)?;
    json.push(b'\n');
    fs::write(&path, json).map_err(io_err(path.display().to_string()))?;
    Ok(path)
}

pub fn sign_manifest(manifest: &Path, secret: &SecretKey) -> Result<PathBuf, XtaskError> {
    let bytes = fs::read(manifest).map_err(io_err(manifest.display().to_string()))?;
    let signature = minisign::sign(None, secret, Cursor::new(bytes), None, None)?;
    let mut name = manifest.as_os_str().to_owned();
    name.push(".minisig");
    let path = PathBuf::from(name);
    fs::write(&path, signature.into_string()).map_err(io_err(path.display().to_string()))?;
    Ok(path)
}

pub fn verify_signed(manifest: &Path, trust: &TrustStore) -> Result<(), XtaskError> {
    let mut name = manifest.as_os_str().to_owned();
    name.push(".minisig");
    let sig_path = PathBuf::from(name);
    let json = fs::read(manifest).map_err(io_err(manifest.display().to_string()))?;
    let sig = fs::read_to_string(&sig_path).map_err(io_err(sig_path.display().to_string()))?;
    if trust.keys().is_empty() {
        return Err(XtaskError::NotPinned(
            "no pinned keys are set in crates/plumecord-update/src/pinned.rs".to_owned(),
        ));
    }
    verify_manifest(&json, &sig, trust)
        .map(|_| ())
        .map_err(|e| XtaskError::NotPinned(e.to_string()))
}

fn repo_root() -> Option<PathBuf> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let from_git = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(manifest_dir)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()));
    from_git
        .unwrap_or_else(|| manifest_dir.join("../.."))
        .canonicalize()
        .ok()
}

fn resolved(dir: &Path) -> Result<PathBuf, XtaskError> {
    let absolute = std::path::absolute(dir).map_err(io_err(dir.display().to_string()))?;
    let mut missing = Vec::new();
    let mut base = absolute.as_path();
    while !base.exists() {
        let Some(name) = base.file_name() else {
            break;
        };
        missing.push(name);
        let Some(parent) = base.parent() else { break };
        base = parent;
    }
    if absolute.components().any(|c| c == Component::ParentDir) && !missing.is_empty() {
        return Err(XtaskError::InsideRepo(dir.display().to_string()));
    }
    let mut full = base
        .canonicalize()
        .map_err(io_err(base.display().to_string()))?;
    full.extend(missing.iter().rev());
    Ok(full)
}

fn ensure_outside_repo(dir: &Path) -> Result<(), XtaskError> {
    let root =
        repo_root().ok_or_else(|| XtaskError::InsideRepo("repository root not found".into()))?;
    if resolved(dir)?.starts_with(&root) {
        return Err(XtaskError::InsideRepo(dir.display().to_string()));
    }
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), XtaskError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(path)
        .map_err(io_err(path.display().to_string()))?;
    file.write_all(bytes)
        .map_err(io_err(path.display().to_string()))
}

fn generate(dir: &Path, keys: &[(&str, &str)]) -> Result<Vec<String>, XtaskError> {
    if keys.iter().any(|(_, password)| password.is_empty()) {
        return Err(XtaskError::EmptyPassword);
    }
    ensure_outside_repo(dir)?;
    if let Some(existing) = keys
        .iter()
        .flat_map(|(stem, _)| [format!("{stem}.key"), format!("{stem}.pub")])
        .map(|name| dir.join(name))
        .find(|path| path.exists())
    {
        return Err(XtaskError::WouldOverwrite(existing.display().to_string()));
    }
    let mut pairs = Vec::new();
    for (_, password) in keys {
        pairs.push(KeyPair::generate_encrypted_keypair(
            KeyAlgorithm::Ed25519,
            Some((*password).to_owned()),
        )?);
    }
    fs::create_dir_all(dir).map_err(io_err(dir.display().to_string()))?;
    for (pair, (stem, _)) in pairs.iter().zip(keys) {
        write_new(
            &dir.join(format!("{stem}.key")),
            &pair.sk.to_box(None)?.to_bytes(),
        )?;
        write_new(
            &dir.join(format!("{stem}.pub")),
            &pair.pk.to_box()?.to_bytes(),
        )?;
    }
    Ok(pairs.iter().map(|pair| pair.pk.to_base64()).collect())
}

pub fn keygen(
    dir: &Path,
    primary_password: &str,
    backup_password: &str,
) -> Result<GeneratedKeys, XtaskError> {
    let mut keys = generate(
        dir,
        &[("primary", primary_password), ("backup", backup_password)],
    )?
    .into_iter();
    let (primary, backup) = (
        keys.next().unwrap_or_default(),
        keys.next().unwrap_or_default(),
    );
    Ok(GeneratedKeys {
        primary_id: KeyId::of(&primary),
        backup_id: KeyId::of(&backup),
        primary,
        backup,
    })
}

pub fn keygen_ci(dir: &Path, password: &str) -> Result<String, XtaskError> {
    Ok(generate(dir, &[("ci", password)])?.remove(0))
}

fn prompt_new_password(label: &str) -> Result<String, XtaskError> {
    let first = rpassword::prompt_password(format!("Password for the {label} key: "))
        .map_err(io_err("reading password"))?;
    let second = rpassword::prompt_password(format!("Repeat the {label} password: "))
        .map_err(io_err("reading password"))?;
    if first != second {
        return Err(XtaskError::PasswordMismatch);
    }
    Ok(first)
}

pub fn keygen_command(args: &KeygenArgs) -> Result<(), XtaskError> {
    ensure_outside_repo(&args.out)?;
    if args.ci {
        let ci = keygen_ci(&args.out, &prompt_new_password("CI")?)?;
        println!("CI key written to {}", args.out.display());
        println!("Paste into crates/plumecord-update/src/pinned.rs\n");
        println!("pub const CI: &str = \"{ci}\";");
        println!("\nKey id {}", KeyId::of(&ci));
        println!(
            "Store ci.key as the secret PLUMECORD_CI_KEY and its password as PLUMECORD_CI_KEY_PASSWORD, then release once with the primary and --add-key {}",
            args.out.join("ci.pub").display()
        );
        return Ok(());
    }
    let primary = prompt_new_password("primary")?;
    let backup = prompt_new_password("backup")?;
    let keys = keygen(&args.out, &primary, &backup)?;
    println!("Keys written to {}", args.out.display());
    println!("Paste into crates/plumecord-update/src/pinned.rs\n");
    println!("pub const PRIMARY: &str = \"{}\";", keys.primary);
    println!("pub const BACKUP: &str = \"{}\";", keys.backup);
    println!("\nKey ids (for --revoke-key checks)");
    println!("primary {}", keys.primary_id);
    println!("backup  {}", keys.backup_id);
    Ok(())
}

pub fn manifest_command(args: &ManifestArgs) -> Result<(), XtaskError> {
    let keys = key_changes(&args.add_key, &args.revoke_key)?;
    let manifest = build_manifest(
        &args.dist,
        args.channel,
        args.version.clone(),
        args.serial,
        args.downgrade_from.clone(),
        keys,
    )?;
    let path = write_manifest(&args.dist, &manifest)?;
    println!(
        "Wrote {} ({} files, {} keys added, {} revoked)",
        path.display(),
        manifest.files.len(),
        manifest.keys.add.len(),
        manifest.keys.revoke.len()
    );
    Ok(())
}

pub fn review(manifest_path: &Path) -> Result<Manifest, XtaskError> {
    let release = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let json = fs::read(manifest_path).map_err(io_err(manifest_path.display().to_string()))?;
    let manifest: Manifest = serde_json::from_slice(&json)?;
    let mut expected: BTreeSet<String> = [MANIFEST_NAME, SIGNATURE_NAME].map(str::to_owned).into();
    for entry in &manifest.files {
        let name = asset_name(&entry.path);
        let path = release.join(&name);
        let bytes = fs::read(&path).map_err(io_err(path.display().to_string()))?;
        verify_file(entry, &bytes).map_err(|err| XtaskError::Build(format!("{name}: {err}")))?;
        expected.insert(name);
    }
    let listing = fs::read_dir(release).map_err(io_err(release.display().to_string()))?;
    let extra: Vec<String> = listing
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !expected.contains(name))
        .collect();
    if !extra.is_empty() {
        return Err(XtaskError::Build(format!(
            "{} holds files the manifest does not list: {}",
            release.display(),
            extra.join(", ")
        )));
    }
    Ok(manifest)
}

#[must_use]
pub fn summary(manifest: &Manifest) -> String {
    let mut lines = vec![
        format!("Version  {}", manifest.version),
        format!("Serial   {}", manifest.serial),
        format!("Channel  {}", manifest.channel),
        format!("Files    {}, every one matches", manifest.files.len()),
    ];
    for key in &manifest.keys.add {
        lines.push(format!("ADDS KEY    {} {key}", KeyId::of(key)));
    }
    for id in &manifest.keys.revoke {
        lines.push(format!("REVOKES KEY {id}"));
    }
    if manifest.keys.add.is_empty() && manifest.keys.revoke.is_empty() {
        lines.push("Keys     no changes".to_owned());
    }
    for version in &manifest.downgrade_allowed_from {
        lines.push(format!("Allows a downgrade from {version}"));
    }
    lines.join("\n")
}

pub fn sign_command(args: &SignArgs) -> Result<(), XtaskError> {
    println!("{}", summary(&review(&args.manifest)?));
    let password = match &args.password_file {
        Some(path) => fs::read_to_string(path)
            .map_err(io_err("reading password file"))?
            .trim_end_matches(['\r', '\n'])
            .to_owned(),
        None => rpassword::prompt_password("Key password: ").map_err(io_err("reading password"))?,
    };
    let secret = SecretKey::from_file(&args.key, Some(password))?;
    let reviewed = review(&args.manifest)?;
    let sig = sign_manifest(&args.manifest, &secret)?;
    if review(&args.manifest)? != reviewed {
        let _ = fs::remove_file(&sig);
        return Err(XtaskError::Build(
            "the release changed while it was signed, nothing is signed".to_owned(),
        ));
    }
    println!("Wrote {}", sig.display());
    verify_signed(&args.manifest, &TrustStore::pinned()).map_err(|e| {
        XtaskError::NotPinned(format!("{e} (signature was written to {})", sig.display()))
    })?;
    println!("Verified against the pinned keys");
    Ok(())
}

pub fn build_setup(release: &Path, out: &Path, trust: &TrustStore) -> Result<(), XtaskError> {
    let manifest_path = release.join(MANIFEST_NAME);
    verify_signed(&manifest_path, trust)?;
    let read = |name: &str| {
        let path = release.join(name);
        fs::read(&path).map_err(io_err(path.display().to_string()))
    };
    let json = read(MANIFEST_NAME)?;
    let manifest: Manifest = serde_json::from_slice(&json)?;
    let mut assets = BTreeMap::new();
    for entry in &manifest.files {
        let name = asset_name(&entry.path);
        let bytes = read(&name)?;
        verify_file(entry, &bytes).map_err(|err| XtaskError::Build(format!("{name}: {err}")))?;
        assets.insert(name, bytes);
    }
    let launcher = manifest
        .files
        .iter()
        .find(|entry| entry.path.as_str() == LAUNCHER)
        .map(|entry| assets[&asset_name(&entry.path)].clone())
        .ok_or_else(|| XtaskError::Build(format!("the manifest lists no {LAUNCHER}")))?;
    assets.insert(SIGNATURE_NAME.to_owned(), read(SIGNATURE_NAME)?);
    assets.insert(MANIFEST_NAME.to_owned(), json);
    fs::write(out, plumecord_update::setup::pack(&launcher, &assets))
        .map_err(io_err(out.display().to_string()))
}

pub fn setup_command(args: &SetupArgs) -> Result<(), XtaskError> {
    let dist = args
        .dist
        .clone()
        .unwrap_or_else(|| crate::sunbird::root().join("dist"));
    let out = dist.join(SETUP_NAME);
    build_setup(&dist.join("release"), &out, &TrustStore::pinned())?;
    let size = fs::metadata(&out).map_or(0, |meta| meta.len());
    println!("Wrote {} ({} MB)", out.display(), size >> 20);
    Ok(())
}
