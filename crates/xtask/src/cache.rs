use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use crate::XtaskError;
use crate::sunbird::io_err;

const CACHE_SIZE: &str = "30G";
const DEFAULT_SLOTS: usize = 2;

fn sccache() -> Option<&'static Path> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let found = Command::new("sccache")
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success());
            if !found {
                eprintln!("sccache not found, builds run uncached: cargo install sccache --locked");
            }
            found.then(|| PathBuf::from("sccache"))
        })
        .as_deref()
}

pub(crate) fn wrap(command: &mut Command) {
    if command.get_program() != "cargo"
        || std::env::var_os("RUSTC_WRAPPER").is_some()
        || std::env::var_os("PLUMECORD_SCCACHE").is_some_and(|value| value == "off")
    {
        return;
    }
    if let Some(sccache) = sccache() {
        command.env("RUSTC_WRAPPER", sccache);
        if std::env::var_os("SCCACHE_CACHE_SIZE").is_none() {
            command.env("SCCACHE_CACHE_SIZE", CACHE_SIZE);
        }
    }
}

pub(crate) struct Slot {
    _file: Arc<File>,
}

#[must_use]
pub fn slot_count(value: Option<&str>) -> usize {
    value
        .and_then(|value| value.parse().ok())
        .filter(|count| *count > 0)
        .unwrap_or(DEFAULT_SLOTS)
}

fn open(path: &Path) -> Result<File, XtaskError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io_err(parent.display().to_string()))?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(io_err(path.display().to_string()))
}

static HELD: Mutex<Weak<File>> = Mutex::new(Weak::new());

pub(crate) fn slot() -> Result<Slot, XtaskError> {
    let held = HELD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .upgrade();
    if let Some(file) = held {
        return Ok(Slot { _file: file });
    }
    let file = Arc::new(acquire()?);
    *HELD.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(&file);
    Ok(Slot { _file: file })
}

fn acquire() -> Result<File, XtaskError> {
    let dir = std::env::temp_dir().join("plumecord-build-slots");
    let count = slot_count(std::env::var("PLUMECORD_BUILD_SLOTS").ok().as_deref());
    let mut waiting = false;
    loop {
        for n in 0..count {
            let path = dir.join(format!("{n}.lock"));
            let file = open(&path)?;
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(err)) => {
                    return Err(io_err(path.display().to_string())(err));
                }
            }
        }
        if !waiting {
            eprintln!(
                "waiting for a build slot, {count} heavy builds run already (PLUMECORD_BUILD_SLOTS)"
            );
            waiting = true;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

pub(crate) fn exclusive(path: &Path) -> Result<File, XtaskError> {
    let lock = path.with_extension("lock");
    let file = open(&lock)?;
    if file.try_lock().is_err() {
        eprintln!("waiting for {}, another run holds it", path.display());
        file.lock().map_err(io_err(lock.display().to_string()))?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_count_defaults_to_two_and_refuses_zero() {
        assert_eq!(slot_count(None), 2);
        assert_eq!(slot_count(Some("3")), 3);
        assert_eq!(slot_count(Some("0")), 2);
        assert_eq!(slot_count(Some("many")), 2);
    }

    #[test]
    fn exclusive_lock_blocks_a_second_holder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tree");
        let held = exclusive(&path).unwrap();
        let other = open(&path.with_extension("lock")).unwrap();
        assert!(other.try_lock().is_err());
        drop(held);
        assert!(other.try_lock().is_ok());
    }

    #[test]
    fn wraps_only_cargo() {
        let mut git = Command::new("git");
        wrap(&mut git);
        assert!(git.get_envs().next().is_none());
    }
}
