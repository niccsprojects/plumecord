use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const LAUNCHER: &str = "plumecord-test.exe";
pub const LOADER: &str = "plumecord-test.dll";
pub const DATA: &str = "plumecord-test";
pub const HALF_COPIED: &str = "plumecord-test.new";
const LEFT_OUT: [&str; 5] = [
    "databases",
    "cache",
    "exports",
    "message-logger.json",
    "message-logger.json.next",
];

fn named(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|found| found.eq_ignore_ascii_case(name))
}

#[must_use]
pub fn is_loader(path: &Path) -> bool {
    named(path, LOADER)
}

#[must_use]
pub fn loader_beside(exe: &Path) -> Option<PathBuf> {
    named(exe, LAUNCHER).then(|| exe.with_file_name(LOADER))
}

#[must_use]
pub fn has_copy(data: &Path) -> bool {
    data.join(DATA).is_dir()
}

pub fn copy_settings(data: &Path, normal: &str) -> io::Result<()> {
    if has_copy(data) {
        return Ok(());
    }
    let half = data.join(HALF_COPIED);
    remove(&half)?;
    fs::create_dir_all(&half)?;
    let from = data.join(normal);
    if from.is_dir() {
        copy_into(&from, &half)?;
    }
    fs::rename(&half, data.join(DATA))
}

fn copy_into(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, kind) = (entry.path(), entry.file_type()?);
        if LEFT_OUT.iter().any(|name| named(&path, name)) {
            continue;
        }
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_into(&path, &target)?;
        } else if kind.is_file() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

pub fn forget(data: &Path) -> io::Result<()> {
    let half = remove(&data.join(HALF_COPIED));
    remove(&data.join(DATA)).and(half)
}

fn remove(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_build_gets_a_copy_and_going_back_keeps_the_real_settings() {
        let data = std::env::temp_dir().join(format!("plumecord-test-copy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let real = data.join("plumecord");
        fs::create_dir_all(real.join("storage")).unwrap();
        fs::write(real.join("storage/a.json"), "mine").unwrap();
        fs::write(real.join("storage/message-logger.json"), "messages").unwrap();
        fs::create_dir_all(data.join(HALF_COPIED).join("storage")).unwrap();
        fs::write(data.join(HALF_COPIED).join("storage/a.json"), "half").unwrap();
        let copied = data.join(DATA).join("storage/a.json");

        copy_settings(&data, "plumecord").unwrap();
        assert_eq!(fs::read(&copied).unwrap(), b"mine");
        assert!(!copied.with_file_name("message-logger.json").exists());
        fs::write(&copied, "tried").unwrap();
        copy_settings(&data, "plumecord").unwrap();
        assert_eq!(fs::read(&copied).unwrap(), b"tried");

        forget(&data).unwrap();
        forget(&data).unwrap();
        assert!(!has_copy(&data));
        assert_eq!(fs::read(real.join("storage/a.json")).unwrap(), b"mine");
        assert!(real.join("storage/message-logger.json").is_file());
        fs::remove_dir_all(data).unwrap();
    }
}
