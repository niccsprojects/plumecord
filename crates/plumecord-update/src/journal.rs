use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::malformed;
use crate::manifest::SafePath;
use crate::stage::StageError;

pub const RESERVED_PREFIX: &str = ".plumecord-";
pub const OLD_DIR: &str = ".plumecord-old";
const DISCARD_DIR: &str = ".plumecord-discard";
const TRASH_DIR: &str = ".plumecord-trash";
const ACCESS_DENIED: i32 = 5;
const SHARING_VIOLATION: i32 = 32;
const BUSY_RETRIES: u32 = 20;
const BUSY_PAUSE: Duration = Duration::from_millis(50);
const JOURNAL: &str = ".plumecord-pending";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Clean,
    Finished,
    RolledBack,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Journal {
    pub serial: u64,
    #[serde(default)]
    pub repair: bool,
    pub replaced: Vec<SafePath>,
    pub added: Vec<SafePath>,
}

impl Journal {
    pub fn write(&self, install_dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        write_atomic(&install_dir.join(JOURNAL), &bytes)
    }

    fn read(install_dir: &Path) -> Result<Option<Self>, StageError> {
        match fs::read(install_dir.join(JOURNAL)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).map_err(malformed)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn undo(&self, install_dir: &Path) -> io::Result<()> {
        let old = install_dir.join(OLD_DIR);
        let discard = install_dir.join(DISCARD_DIR);
        for path in &self.replaced {
            let backup = resolve(&old, path);
            if present(&backup) {
                let target = resolve(install_dir, path);
                displace(&target, &resolve(&discard, path))?;
                rename(&backup, &target)?;
            }
        }
        for path in &self.added {
            displace(&resolve(install_dir, path), &resolve(&discard, path))?;
        }
        clear(install_dir);
        remove_journal(install_dir)
    }
}

pub fn recover(install_dir: &Path, state_path: &Path) -> Result<Recovery, StageError> {
    let Some(journal) = Journal::read(install_dir)? else {
        clear(install_dir);
        return Ok(Recovery::Clean);
    };
    let finished =
        |serial| serial > journal.serial || (serial == journal.serial && !journal.repair);
    if persisted_serial(state_path)?.is_some_and(finished) {
        clear(install_dir);
        remove_journal(install_dir)?;
        Ok(Recovery::Finished)
    } else {
        journal.undo(install_dir)?;
        Ok(Recovery::RolledBack)
    }
}

pub fn leftover(install_dir: &Path) -> Option<PathBuf> {
    [OLD_DIR, DISCARD_DIR]
        .into_iter()
        .map(|dir| install_dir.join(dir))
        .find(|dir| present(dir))
}

pub fn finish(install_dir: &Path) {
    let _ = remove_journal(install_dir);
    clear(install_dir);
}

pub fn persisted_serial(state_path: &Path) -> io::Result<Option<u64>> {
    #[derive(Deserialize)]
    struct Serial {
        serial: u64,
    }
    match fs::read(state_path) {
        Ok(bytes) => Ok(serde_json::from_slice::<Serial>(&bytes)
            .ok()
            .map(|state| state.serial)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn is_reserved(path: &SafePath) -> bool {
    path.as_str()
        .get(..RESERVED_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(RESERVED_PREFIX))
}

pub fn resolve(base: &Path, path: &SafePath) -> PathBuf {
    path.as_str()
        .split('/')
        .fold(base.to_path_buf(), |full, segment| full.join(segment))
}

pub fn present(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub fn move_into(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    rename(from, to)
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    patiently(|| fs::rename(from, to))
}

fn patiently(change: impl Fn() -> io::Result<()>) -> io::Result<()> {
    #[cfg(test)]
    cut::step()?;
    let mut left = BUSY_RETRIES;
    loop {
        match change() {
            Err(error) if left > 0 && briefly_busy(&error) => {
                left -= 1;
                std::thread::sleep(BUSY_PAUSE);
            }
            result => return result,
        }
    }
}

fn briefly_busy(error: &io::Error) -> bool {
    cfg!(windows)
        && matches!(
            error.raw_os_error(),
            Some(ACCESS_DENIED | SHARING_VIOLATION)
        )
}

pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg(test)]
    cut::step()?;
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let result = write_synced(&temp, bytes).and_then(|()| rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn displace(target: &Path, aside: &Path) -> io::Result<()> {
    if present(target) {
        move_into(target, aside)?;
    }
    Ok(())
}

fn clear(install_dir: &Path) {
    #[cfg(test)]
    if cut::step().is_err() {
        return;
    }
    let trash = install_dir.join(TRASH_DIR);
    let _ = fs::remove_dir_all(&trash);
    for dir in [OLD_DIR, DISCARD_DIR].map(|name| install_dir.join(name)) {
        if fs::remove_dir_all(&dir).is_err() && present(&dir) {
            set_aside(&dir, &trash);
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

fn set_aside(dir: &Path, trash: &Path) {
    for item in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = item.path();
        if item.file_type().is_ok_and(|kind| kind.is_dir()) {
            set_aside(&path, trash);
        } else if fs::remove_file(&path).is_err() {
            let free = (0..10_000u32)
                .map(|n| trash.join(n.to_string()))
                .find(|target| !present(target));
            if let Some(target) = free {
                let _ = move_into(&path, &target);
            }
        }
    }
}

pub fn remove_journal(install_dir: &Path) -> io::Result<()> {
    match patiently(|| fs::remove_file(install_dir.join(JOURNAL))) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub mod cut {
    use std::cell::Cell;
    use std::io;

    thread_local! {
        static LEFT: Cell<usize> = const { Cell::new(usize::MAX) };
    }

    pub fn after(steps: usize) {
        LEFT.set(steps);
    }

    pub fn happened() -> bool {
        LEFT.replace(usize::MAX) == 0
    }

    pub fn step() -> io::Result<()> {
        let left = LEFT.get();
        if left == 0 {
            return Err(io::Error::other("the power went out"));
        }
        LEFT.set(left - 1);
        Ok(())
    }
}
