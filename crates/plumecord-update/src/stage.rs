use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::decide::{InstallState, verify_file};
use crate::error::{UpdateError, malformed};
use crate::journal::{
    self, Journal, OLD_DIR, is_reserved, move_into, present, resolve, write_atomic, write_synced,
};
use crate::manifest::{FileEntry, SafePath};

#[derive(Debug, thiserror::Error)]
pub enum StageError {
    #[error(transparent)]
    Update(#[from] UpdateError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("update failed and was rolled back: {0}")]
    RolledBack(io::Error),
    #[error("update failed ({cause}) and rollback failed ({undo}), run recover before launching")]
    Pending { cause: io::Error, undo: io::Error },
}

#[derive(Debug)]
pub struct Staged {
    dir: PathBuf,
    files: Vec<SafePath>,
}

pub fn stage(
    changed: &[FileEntry],
    fetch: &mut dyn FnMut(&FileEntry) -> io::Result<Vec<u8>>,
    staging_dir: &Path,
) -> Result<Staged, StageError> {
    if let Some(entry) = changed.iter().find(|entry| is_reserved(&entry.path)) {
        return Err(malformed(format_args!("reserved path {}", entry.path)).into());
    }
    let mut written = Vec::with_capacity(changed.len());
    let result = changed.iter().try_for_each(|entry| {
        let bytes = fetch(entry)?;
        verify_file(entry, &bytes)?;
        let path = resolve(staging_dir, &entry.path);
        written.push(path.clone());
        write_synced(&path, &bytes).map_err(StageError::from)
    });
    if let Err(error) = result {
        for path in &written {
            let _ = fs::remove_file(path);
        }
        return Err(error);
    }
    Ok(Staged {
        dir: staging_dir.to_path_buf(),
        files: changed.iter().map(|entry| entry.path.clone()).collect(),
    })
}

impl Staged {
    pub fn commit(
        self,
        install_dir: &Path,
        state_path: &Path,
        new_state: &InstallState,
    ) -> Result<(), StageError> {
        self.apply(install_dir, state_path, new_state, false)
    }

    pub fn repair(
        self,
        install_dir: &Path,
        state_path: &Path,
        new_state: &InstallState,
    ) -> Result<(), StageError> {
        self.apply(install_dir, state_path, new_state, true)
    }

    fn apply(
        self,
        install_dir: &Path,
        state_path: &Path,
        new_state: &InstallState,
        same_serial: bool,
    ) -> Result<(), StageError> {
        journal::recover(install_dir, state_path)?;
        if let Some(dir) = journal::leftover(install_dir) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is left over and could not be removed", dir.display()),
            )
            .into());
        }
        if let Some(seen) = journal::persisted_serial(state_path)?
            && (seen > new_state.serial || (seen == new_state.serial && !same_serial))
        {
            return Err(UpdateError::ReplayedSerial {
                seen,
                got: new_state.serial,
            }
            .into());
        }
        let state = serde_json::to_vec_pretty(new_state).map_err(io::Error::other)?;
        fs::create_dir_all(install_dir)?;
        let (replaced, added) = self
            .files
            .into_iter()
            .partition(|path| present(&resolve(install_dir, path)));
        let journal = Journal {
            serial: new_state.serial,
            replaced,
            added,
        };
        journal.write(install_dir)?;
        let result =
            swap(&journal, &self.dir, install_dir).and_then(|()| write_atomic(state_path, &state));
        match result {
            Ok(()) => {
                journal::finish(install_dir);
                Ok(())
            }
            Err(cause) => match journal.undo(install_dir) {
                Ok(()) => Err(StageError::RolledBack(cause)),
                Err(undo) => Err(StageError::Pending { cause, undo }),
            },
        }
    }
}

fn swap(journal: &Journal, staging_dir: &Path, install_dir: &Path) -> io::Result<()> {
    let old = install_dir.join(OLD_DIR);
    for path in &journal.replaced {
        let target = resolve(install_dir, path);
        move_into(&target, &resolve(&old, path))?;
        move_into(&resolve(staging_dir, path), &target)?;
    }
    for path in &journal.added {
        move_into(&resolve(staging_dir, path), &resolve(install_dir, path))?;
    }
    Ok(())
}
