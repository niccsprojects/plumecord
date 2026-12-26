use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use plumecord_update::pinned::{CI, REVOKED, UNSET};
use plumecord_update::{
    FileEntry, KeyChanges, KeyId, Manifest, Sha256Hex, TrustStore, Verified, verify_file,
    verify_manifest,
};

use crate::XtaskError;
use crate::compat::{LAUNCHER, MANIFEST, SIGNATURE, read, read_published};
use crate::discord::{download_release, fail};
use crate::dist::reset;
use crate::release::{review, secret, sign_manifest, write_manifest};
use crate::sunbird::{io_err, root};

pub const STEP: &str = "step";
pub const SERIAL: u64 = 109;
pub const FROM: &str =
    "https://github.com/niccsprojects/plumecord/releases/download/v0.1.0-beta.55";
pub const FILES: [&str; 3] = [LAUNCHER, MANIFEST, SIGNATURE];

#[derive(Debug, Args)]
pub struct StepArgs {
    #[arg(
        long,
        help = "The release directory of the last version that was published as single files, downloaded when it is not named"
    )]
    pub from: Option<PathBuf>,
    #[arg(
        long,
        help = "The dist directory whose launcher older versions get, default dist"
    )]
    pub dist: Option<PathBuf>,
    #[arg(long, help = "The secret key file")]
    pub key: PathBuf,
    #[arg(
        long,
        help = "Read the key password from this file instead of prompting"
    )]
    pub password_file: Option<PathBuf>,
}

fn launcher(manifest: &Manifest) -> Result<&FileEntry, XtaskError> {
    manifest
        .files
        .iter()
        .find(|entry| entry.path.as_str() == LAUNCHER)
        .ok_or_else(|| fail(format!("the manifest lists no {LAUNCHER}")))
}

fn others(manifest: &Manifest) -> Vec<&FileEntry> {
    manifest
        .files
        .iter()
        .filter(|entry| entry.path.as_str() != LAUNCHER)
        .collect()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CiKeys<'a> {
    pub current: Option<&'a str>,
    pub revoked: &'a [&'a str],
}

impl CiKeys<'_> {
    #[must_use]
    pub fn pinned() -> CiKeys<'static> {
        CiKeys {
            current: (CI != UNSET).then_some(CI),
            revoked: REVOKED,
        }
    }

    fn names_a_revoked_one(&self, step: &Manifest) -> bool {
        step.keys
            .add
            .iter()
            .any(|key| self.revoked.contains(&key.as_str()))
    }

    fn fit(&self, added: &[String]) -> bool {
        match (self.current, added) {
            (Some(current), [added]) => added == current,
            (None, [added]) => self.revoked.contains(&added.as_str()),
            (current, []) => current.is_none(),
            _ => false,
        }
    }
}

pub fn make(
    from: &Path,
    launcher: &[u8],
    ci: Option<&str>,
    trust: &TrustStore,
) -> Result<Manifest, XtaskError> {
    let last = read_published(from, trust)?.manifest;
    if last.serial >= SERIAL {
        return Err(fail(format!(
            "{} has serial {}, the step only leads there from below {SERIAL}",
            last.version, last.serial
        )));
    }
    let mut files = last.files;
    for entry in &mut files {
        if entry.path.as_str() == LAUNCHER {
            entry.sha256 = Sha256Hex::of(launcher);
            entry.size = launcher.len() as u64;
        }
    }
    Ok(Manifest {
        serial: SERIAL,
        files,
        downgrade_allowed_from: Vec::new(),
        keys: KeyChanges {
            add: ci.into_iter().map(str::to_owned).collect(),
            revoke: Vec::new(),
        },
        ..last
    })
}

fn verified(json: &[u8], signature: &[u8], trust: &TrustStore) -> Result<Verified, XtaskError> {
    verify_manifest(json, &String::from_utf8_lossy(signature), trust)
        .map_err(|err| fail(format!("{MANIFEST}: {err}")))
}

fn signed(json: &[u8], signature: &[u8], trust: &TrustStore) -> Result<Manifest, XtaskError> {
    verified(json, signature, trust).map(|verified| verified.manifest().clone())
}

pub fn open(dir: &Path, trust: &TrustStore) -> Result<Manifest, XtaskError> {
    let manifest = signed(&read(dir, MANIFEST)?, &read(dir, SIGNATURE)?, trust)?;
    if manifest.serial != SERIAL {
        return Err(fail(format!(
            "{} is not the step for older versions, that one has serial {SERIAL}",
            dir.join(MANIFEST).display()
        )));
    }
    verify_file(launcher(&manifest)?, &read(dir, LAUNCHER)?)
        .map_err(|err| fail(format!("{}: {err}", dir.display())))?;
    Ok(manifest)
}

pub fn check(dir: &Path, ci: CiKeys<'_>, trust: &TrustStore) -> Result<Manifest, XtaskError> {
    let manifest = open(dir, trust)?;
    let by = verified(&read(dir, MANIFEST)?, &read(dir, SIGNATURE)?, trust)?;
    if ci.current.is_some_and(|key| *by.signer() == KeyId::of(key)) {
        return Err(fail(format!(
            "{} is signed by the CI key, only the primary or the backup sign it",
            dir.join(MANIFEST).display()
        )));
    }
    if ci.fit(&manifest.keys.add) && manifest.keys.revoke.is_empty() {
        return Ok(manifest);
    }
    Err(fail(format!(
        "{} has to add the CI key that is pinned here and change no other key, or older versions refuse what GitHub signs",
        dir.join(MANIFEST).display()
    )))
}

pub type Get<'a> = dyn FnMut(&str, u64) -> Result<Vec<u8>, XtaskError> + 'a;

pub fn settle(
    dist: &Path,
    ci: CiKeys<'_>,
    trust: &TrustStore,
    get: &mut Get<'_>,
) -> Result<(), XtaskError> {
    const CAP: u64 = 1 << 20;
    let dir = dist.join(STEP);
    let (json, signature) = (get(MANIFEST, CAP)?, get(SIGNATURE, CAP)?);
    let published = signed(&json, &signature, trust)?;
    if published.serial < SERIAL {
        let step = check(&dir, ci, trust).map_err(|err| {
            fail(format!(
                "{err}\n{} was published as single files, so make the step for it with `cargo xtask step`",
                published.version
            ))
        })?;
        if others(&step) != others(&published) {
            return Err(fail(format!(
                "the step in {} was not made from {}, which is published now",
                dir.display(),
                published.version
            )));
        }
        return Ok(());
    }
    if ci.names_a_revoked_one(&published) || !ci.fit(&published.keys.add) {
        if dir.join(MANIFEST).is_file() && read(&dir, MANIFEST)? != json {
            let step = check(&dir, ci, trust)?;
            if ci.names_a_revoked_one(&step) || others(&step) != others(&published) {
                return Err(fail(format!(
                    "the step in {} does not replace the published one, make it again with `cargo xtask step`",
                    dir.display()
                )));
            }
            println!("ok    a new step replaces the published one, whose keys are out of date");
            return Ok(());
        }
        println!(
            "note  the published step names other keys than this commit, `cargo xtask step` makes a new one"
        );
    }
    let exe = get(LAUNCHER, launcher(&published)?.size)?;
    fs::create_dir_all(&dir).map_err(io_err(dir.display().to_string()))?;
    for (name, bytes) in FILES.into_iter().zip([exe, json, signature]) {
        let path = dir.join(name);
        if path.is_file() && read(&dir, name)? != bytes {
            return Err(fail(format!(
                "{} is not the published {name}, which never changes again",
                path.display()
            )));
        }
        fs::write(&path, bytes).map_err(io_err(path.display().to_string()))?;
    }
    check(&dir, ci, trust).map(drop)
}

pub fn write(
    from: &Path,
    dist: &Path,
    ci: CiKeys<'_>,
    trust: &TrustStore,
    sign: impl FnOnce(&Path) -> Result<PathBuf, XtaskError>,
) -> Result<Manifest, XtaskError> {
    let release = dist.join("release");
    review(&release.join(MANIFEST))?;
    let exe = read(&release, LAUNCHER)?;
    let manifest = make(from, &exe, ci.current, trust)?;
    let dir = dist.join(STEP);
    reset(&dir)?;
    let path = dir.join(LAUNCHER);
    fs::write(&path, exe).map_err(io_err(path.display().to_string()))?;
    sign(&write_manifest(&dir, &manifest)?)?;
    check(&dir, ci, trust)
}

pub fn published(dist: &Path) -> Result<PathBuf, XtaskError> {
    let from = dist.join("step-from");
    reset(&from)?;
    download_release(FROM, &from)?;
    Ok(from)
}

pub fn command(args: &StepArgs) -> Result<(), XtaskError> {
    let dist = args.dist.clone().unwrap_or_else(|| root().join("dist"));
    let from = match &args.from {
        Some(from) => from.clone(),
        None => published(&dist)?,
    };
    let manifest = write(
        &from,
        &dist,
        CiKeys::pinned(),
        &TrustStore::pinned(),
        |path| sign_manifest(path, &secret(&args.key, args.password_file.as_deref())?),
    )?;
    println!(
        "Wrote {}, it gives {} the new launcher as serial {SERIAL}. Every later release carries the same three files",
        dist.join(STEP).display(),
        manifest.version
    );
    Ok(())
}
