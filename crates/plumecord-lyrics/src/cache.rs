use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{Asked, Found, LONGEST_FILE};

const MOST: usize = 200;
const DAY: Duration = Duration::from_hours(24);
const LIST: &str = "list.jsonl";
const LONGEST_LIST: usize = 16 << 20;
const ENDINGS: [&str; 2] = ["json", "part"];

#[derive(Serialize, Deserialize)]
pub struct Kept {
    pub found: Found,
    #[serde(default)]
    pub own: i32,
    #[serde(default)]
    again: bool,
}

pub struct Cache {
    folder: PathBuf,
}

fn read(path: &Path, most: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    let most = u64::try_from(most).ok()?;
    file.take(most + 1).read_to_end(&mut bytes).ok()?;
    (u64::try_from(bytes.len()).ok()? <= most).then_some(bytes)
}

fn age(path: &Path) -> Option<Duration> {
    let changed = fs::metadata(path).ok()?.modified().ok()?;
    Some(changed.elapsed().unwrap_or_default())
}

impl Cache {
    #[must_use]
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn path(&self, song: &Asked) -> PathBuf {
        let mut name = String::new();
        for byte in Sha256::digest(song.key().as_bytes()).iter().take(16) {
            let _ = write!(name, "{byte:02x}");
        }
        self.folder.join(name).with_extension("json")
    }

    fn kept(path: &Path) -> Option<Kept> {
        serde_json::from_slice(&read(path, 2 * LONGEST_FILE)?).ok()
    }

    #[must_use]
    pub fn get(&self, song: &Asked) -> Option<Kept> {
        let path = self.path(song);
        let kept = Self::kept(&path)?;
        if kept.again || kept.found == Found::Nothing {
            return (age(&path)? < DAY).then_some(kept);
        }
        if let Ok(file) = File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(kept)
    }

    fn is_ours(&self) -> io::Result<()> {
        if fs::symlink_metadata(&self.folder)?.is_dir() {
            Ok(())
        } else {
            Err(io::ErrorKind::NotADirectory.into())
        }
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        self.is_ours()?;
        let part = path.with_extension("part");
        fs::write(&part, bytes)?;
        fs::rename(&part, path)
    }

    /// # Errors
    /// When the folder can't be written.
    pub fn keep(&self, song: &Asked, found: &Found, again: bool) -> io::Result<()> {
        let path = self.path(song);
        let own = Self::kept(&path)
            .filter(|kept| kept.found == *found)
            .map_or(0, |kept| kept.own);
        let kept = serde_json::to_vec(&Kept {
            found: found.clone(),
            own,
            again,
        })?;
        self.write(&path, &kept)?;
        let mut songs = self
            .files()?
            .filter(|path| path.extension().is_some_and(|ending| ending == "json"))
            .filter_map(|path| Some((age(&path)?, path)))
            .collect::<Vec<_>>();
        songs.sort_unstable();
        for (_, old) in songs.iter().skip(MOST) {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }

    /// # Errors
    /// When the folder can't be written.
    pub fn keep_own(&self, song: &Asked, own: i32) -> io::Result<()> {
        let path = self.path(song);
        let mut kept = Self::kept(&path).ok_or(io::ErrorKind::NotFound)?;
        kept.own = own;
        self.write(&path, &serde_json::to_vec(&kept)?)
    }

    #[must_use]
    pub fn list(&self) -> Option<(Vec<u8>, bool)> {
        let path = self.folder.join(LIST);
        let fresh = age(&path)? < 7 * DAY;
        Some((read(&path, LONGEST_LIST)?, fresh))
    }

    /// # Errors
    /// When the folder can't be written.
    pub fn keep_list(&self, bytes: &[u8]) -> io::Result<()> {
        self.write(&self.folder.join(LIST), bytes)
    }

    fn files(&self) -> io::Result<impl Iterator<Item = PathBuf>> {
        self.is_ours()?;
        Ok(fs::read_dir(&self.folder)?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .and_then(|ending| ending.to_str())
                    .is_some_and(|ending| ENDINGS.contains(&ending))
            }))
    }

    /// # Errors
    /// When a file is there and can't be deleted.
    pub fn clear(&self) -> io::Result<()> {
        let files = match self.files() {
            Ok(files) => files,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        let mut cleared = Ok(());
        for path in files {
            cleared = fs::remove_file(path).and(cleared);
        }
        cleared
    }
}
