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
        let seen = journal::persisted_serial(state_path)?;
        if let Some(seen) = seen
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
            repair: seen == Some(new_state.serial),
            replaced,
            added,
        };
        journal.write(install_dir)?;
        let mut result =
            swap(&journal, &self.dir, install_dir).and_then(|()| write_atomic(state_path, &state));
        if journal.repair {
            result = result.and_then(|()| journal::remove_journal(install_dir));
        }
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::journal::{Recovery, cut, persisted_serial, recover};
    use crate::manifest::{Channel, Sha256Hex};
    use crate::trust::TrustStore;

    type Files = BTreeMap<String, String>;

    const BEFORE: [(&str, &str); 3] = [
        ("bin/plumecord.dll", "damaged"),
        ("mods/core.wasm", "damaged too"),
        ("mods/theme.css", "css"),
    ];
    const FETCHED: [(&str, &str); 4] = [
        ("bin/plumecord.dll", "dll"),
        ("mods/core.wasm", "core"),
        ("mods/extra.css", "extra"),
        ("new/more.css", "more"),
    ];

    fn owned(files: &[(&str, &str)]) -> Files {
        files
            .iter()
            .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
            .collect()
    }

    fn files_in(root: &Path, dir: &Path, found: &mut Files) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                files_in(root, &path, found);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                found.insert(name.replace('\\', "/"), fs::read_to_string(&path).unwrap());
            }
        }
    }

    fn cut_and_recover(serial: u64, first: usize, second: usize) -> (bool, bool) {
        let root = tempfile::TempDir::new().unwrap();
        let install = root.path().join("install");
        let state_path = root.path().join("state.json");
        for (path, content) in BEFORE {
            write_synced(&install.join(path), content.as_bytes()).unwrap();
        }
        let mut state = InstallState {
            serial: 7,
            version: "0.3.0".parse().unwrap(),
            channel: Channel::Alpha,
            trust: TrustStore::pinned(),
            files: BTreeMap::new(),
        };
        fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();
        state.serial = serial;
        let entries = FETCHED.map(|(path, content)| FileEntry {
            path: path.parse().unwrap(),
            sha256: Sha256Hex::of(content.as_bytes()),
            size: content.len() as u64,
        });
        let staged = stage(
            &entries,
            &mut |entry| Ok(owned(&FETCHED)[entry.path.as_str()].clone().into_bytes()),
            &root.path().join("staging"),
        )
        .unwrap();

        cut::after(first);
        let applied = staged.repair(&install, &state_path, &state).is_ok();
        let first_cut = cut::happened();
        assert!(applied || first_cut);
        cut::after(second);
        let _ = recover(&install, &state_path);
        let second_cut = cut::happened();
        let recovery = recover(&install, &state_path).unwrap();

        let mut found = Files::new();
        files_in(&install, &install, &mut found);
        found.remove(".plumecord-pending.tmp");
        let before = owned(&BEFORE);
        let mut after = before.clone();
        after.extend(owned(&FETCHED));
        let at = format!("serial {serial}, cut after {first} and {second}, {recovery:?}");
        assert!(found == before || found == after, "{at}: {found:?}");
        if recovery != Recovery::Clean {
            assert_eq!(found == before, recovery == Recovery::RolledBack, "{at}");
        }
        assert!(!applied || found == after, "{at}");
        let kept = persisted_serial(&state_path).unwrap();
        assert_eq!(kept, Some(if found == after { serial } else { 7 }), "{at}");
        assert_eq!(recover(&install, &state_path).unwrap(), Recovery::Clean);
        (first_cut, second_cut)
    }

    #[test]
    fn a_cut_at_any_step_leaves_the_old_or_the_new_files() {
        for serial in [7, 8] {
            let mut steps = 0;
            for first in 0.. {
                let mut second = 0;
                let cut = loop {
                    let (first_cut, second_cut) = cut_and_recover(serial, first, second);
                    if !second_cut {
                        break first_cut;
                    }
                    second += 1;
                };
                if !cut {
                    break;
                }
                steps += 1;
            }
            assert!(steps > 10, "serial {serial}: {steps} steps");
        }
    }
}
