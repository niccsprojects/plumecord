mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use common::{Signer, state, store};
use plumecord_update::{
    Channel, FileEntry, InstallState, Recovery, Sha256Hex, StageError, UpdateError, recover, stage,
};
use tempfile::TempDir;

const ORIGINAL: [(&str, &str); 3] = [
    ("bin/plumecord.dll", "dll"),
    ("mods/core.wasm", "core"),
    ("mods/theme.css", "css"),
];
const UPDATE: [(&str, &str); 3] = [
    ("bin/plumecord.dll", "dll2"),
    ("mods/core.wasm", "core2"),
    ("mods/extra.css", "extra"),
];

fn entry(path: &str, content: &str) -> FileEntry {
    FileEntry {
        path: path.parse().unwrap(),
        sha256: Sha256Hex::of(content.as_bytes()),
        size: content.len() as u64,
    }
}

fn entries(files: &[(&str, &str)]) -> Vec<FileEntry> {
    files
        .iter()
        .map(|(path, content)| entry(path, content))
        .collect()
}

fn content_of(path: &str) -> io::Result<Vec<u8>> {
    UPDATE
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, content)| content.as_bytes().to_vec())
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
}

fn write(root: &Path, path: &str, content: &str) {
    let full = root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, content).unwrap();
}

fn read(root: &Path, path: &str) -> Option<String> {
    fs::read_to_string(root.join(path)).ok()
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn old_state() -> InstallState {
    state(7, "0.3.0", Channel::Alpha, store(&[&Signer::new()]))
}

fn new_state(old: &InstallState) -> InstallState {
    let mut next = old.clone();
    next.serial = 8;
    next.version = "0.4.0".parse().unwrap();
    for (path, content) in UPDATE {
        next.files
            .insert(path.parse().unwrap(), Sha256Hex::of(content.as_bytes()));
    }
    next
}

struct Fixture {
    _root: TempDir,
    install: PathBuf,
    staging: PathBuf,
    state_path: PathBuf,
    old: InstallState,
}

impl Fixture {
    fn new(install_name: &str) -> Self {
        let root = TempDir::new().unwrap();
        let install = root.path().join(install_name);
        let staging = root.path().join("staging");
        let state_path = root.path().join("state.json");
        for (path, content) in ORIGINAL {
            write(&install, path, content);
        }
        let old = old_state();
        fs::write(&state_path, serde_json::to_vec(&old).unwrap()).unwrap();
        Self {
            _root: root,
            install,
            staging,
            state_path,
            old,
        }
    }

    fn persisted(&self) -> InstallState {
        serde_json::from_slice(&fs::read(&self.state_path).unwrap()).unwrap()
    }

    fn assert_original(&self) {
        for (path, content) in ORIGINAL {
            assert_eq!(
                read(&self.install, path).as_deref(),
                Some(content),
                "{path}"
            );
        }
        assert_eq!(read(&self.install, "mods/extra.css"), None);
    }

    fn assert_updated(&self) {
        for (path, content) in UPDATE {
            assert_eq!(
                read(&self.install, path).as_deref(),
                Some(content),
                "{path}"
            );
        }
        assert_eq!(
            read(&self.install, "mods/theme.css").as_deref(),
            Some("css")
        );
    }

    fn assert_clean(&self) {
        assert!(!self.install.join(".plumecord-old").exists());
        assert!(!self.install.join(".plumecord-pending").exists());
    }

    fn commit(&self, state_path: &Path) -> Result<(), StageError> {
        let staged = stage(
            &entries(&UPDATE),
            &mut |e| content_of(e.path.as_str()),
            &self.staging,
        )
        .unwrap();
        staged.commit(&self.install, state_path, &new_state(&self.old))
    }

    fn journal(&self, serial: u64) {
        let journal = serde_json::json!({
            "serial": serial,
            "replaced": ["bin/plumecord.dll", "mods/core.wasm"],
            "added": ["mods/extra.css"],
            "written_by": "a newer launcher",
        });
        fs::write(
            self.install.join(".plumecord-pending"),
            serde_json::to_vec(&journal).unwrap(),
        )
        .unwrap();
    }

    fn interrupted(&self) {
        write(&self.install, ".plumecord-old/bin/plumecord.dll", "dll");
        fs::remove_file(self.install.join("bin/plumecord.dll")).unwrap();
        write(&self.install, ".plumecord-old/mods/core.wasm", "core");
        write(&self.install, "mods/core.wasm", "core2");
        write(&self.install, "mods/extra.css", "extra");
        self.journal(8);
    }

    fn snapshot(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files: Vec<_> = files_under(&self.install)
            .into_iter()
            .map(|path| {
                let bytes = fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect();
        files.sort();
        files
    }
}

#[test]
fn stage_rejects_tampered_file() {
    let fixture = Fixture::new("install");
    let result = stage(
        &entries(&UPDATE),
        &mut |e| match e.path.as_str() {
            "mods/core.wasm" => Ok(b"core3".to_vec()),
            path => content_of(path),
        },
        &fixture.staging,
    );
    assert!(matches!(
        result,
        Err(StageError::Update(UpdateError::HashMismatch { path })) if path.as_str() == "mods/core.wasm"
    ));
    assert!(!fixture.staging.exists() || files_under(&fixture.staging).is_empty());
}

#[test]
fn stage_rejects_reserved_path() {
    let fixture = Fixture::new("install");
    let result = stage(
        &[entry(".Plumecord-Old/bin/plumecord.dll", "x")],
        &mut |_| Ok(b"x".to_vec()),
        &fixture.staging,
    );
    assert!(matches!(
        result,
        Err(StageError::Update(UpdateError::Malformed(_)))
    ));
    assert!(!fixture.staging.exists() || files_under(&fixture.staging).is_empty());
}

#[test]
fn commit_rejects_stale_serial() {
    let fixture = Fixture::new("install");
    let staged = stage(
        &entries(&UPDATE),
        &mut |e| content_of(e.path.as_str()),
        &fixture.staging,
    )
    .unwrap();
    let result = staged.commit(&fixture.install, &fixture.state_path, &fixture.old);
    assert!(matches!(
        result,
        Err(StageError::Update(UpdateError::ReplayedSerial {
            seen: 7,
            got: 7
        }))
    ));
    fixture.assert_original();
    fixture.assert_clean();
}

#[test]
fn commit_rolls_back_on_failure() {
    let fixture = Fixture::new("install");
    let blocked = fixture.state_path.with_file_name("state.json.tmp");
    write(&blocked, "keep", "state");
    let result = fixture.commit(&fixture.state_path);
    assert!(
        matches!(result, Err(StageError::RolledBack(_))),
        "{result:?}"
    );
    fixture.assert_original();
    fixture.assert_clean();
    assert_eq!(read(&blocked, "keep").as_deref(), Some("state"));
    assert_eq!(fixture.persisted(), fixture.old);
}

#[test]
fn commits_into_non_ascii_dir() {
    let fixture = Fixture::new("Jürgen-ß");
    fixture.commit(&fixture.state_path).unwrap();
    fixture.assert_updated();
    fixture.assert_clean();
    assert_eq!(fixture.persisted(), new_state(&fixture.old));
}

#[test]
fn recovers_interrupted_commit() {
    let fixture = Fixture::new("install");
    fixture.interrupted();

    let recovery = recover(&fixture.install, &fixture.state_path).unwrap();

    assert_eq!(recovery, Recovery::RolledBack);
    fixture.assert_original();
    fixture.assert_clean();
    assert_eq!(fixture.persisted(), fixture.old);
}

#[test]
fn recover_rolls_back_without_state() {
    let fixture = Fixture::new("install");
    fixture.interrupted();
    fs::remove_file(&fixture.state_path).unwrap();

    let recovery = recover(&fixture.install, &fixture.state_path).unwrap();

    assert_eq!(recovery, Recovery::RolledBack);
    fixture.assert_original();
    fixture.assert_clean();
}

#[test]
fn recover_propagates_state_read_error() {
    let fixture = Fixture::new("install");
    fixture.interrupted();
    let unreadable = fixture.state_path.with_file_name("state-dir");
    write(&unreadable, "keep", "state");
    let before = fixture.snapshot();

    let result = recover(&fixture.install, &unreadable);

    assert!(matches!(result, Err(StageError::Io(_))), "{result:?}");
    assert_eq!(fixture.snapshot(), before);
}

#[test]
fn recover_finishes_completed_commit() {
    let fixture = Fixture::new("install");
    for (path, content) in ORIGINAL {
        write(&fixture.install.join(".plumecord-old"), path, content);
    }
    for (path, content) in UPDATE {
        write(&fixture.install, path, content);
    }
    let next = new_state(&fixture.old);
    fs::write(&fixture.state_path, serde_json::to_vec(&next).unwrap()).unwrap();
    fixture.journal(8);

    let recovery = recover(&fixture.install, &fixture.state_path).unwrap();

    assert_eq!(recovery, Recovery::Finished);
    fixture.assert_updated();
    fixture.assert_clean();
    assert_eq!(fixture.persisted(), next);
}

#[test]
fn commit_resolves_interrupted_commit_first() {
    let fixture = Fixture::new("install");
    write(&fixture.install, ".plumecord-old/mods/core.wasm", "core");
    write(&fixture.install, "mods/core.wasm", "core2");
    write(&fixture.install, "mods/extra.css", "stale");
    fixture.journal(8);

    fixture.commit(&fixture.state_path).unwrap();

    fixture.assert_updated();
    fixture.assert_clean();
}

#[test]
fn a_repair_replaces_files_at_the_same_serial_and_never_goes_back() {
    let fixture = Fixture::new("repair");
    fs::remove_file(fixture.install.join("bin/plumecord.dll")).unwrap();
    write(&fixture.install, "mods/core.wasm", "damaged");
    let staged = |files: &[(&str, &str)]| {
        stage(
            &entries(files),
            &mut |entry| content_of(entry.path.as_str()),
            &fixture.staging,
        )
        .unwrap()
    };
    let broken = [UPDATE[0], UPDATE[1]];
    assert!(matches!(
        staged(&broken).commit(&fixture.install, &fixture.state_path, &fixture.old),
        Err(StageError::Update(UpdateError::ReplayedSerial { .. }))
    ));
    staged(&broken)
        .repair(&fixture.install, &fixture.state_path, &fixture.old)
        .unwrap();
    assert_eq!(
        read(&fixture.install, "bin/plumecord.dll").as_deref(),
        Some("dll2")
    );
    assert_eq!(
        read(&fixture.install, "mods/core.wasm").as_deref(),
        Some("core2")
    );
    let mut older = fixture.old.clone();
    older.serial -= 1;
    assert!(matches!(
        staged(&broken).repair(&fixture.install, &fixture.state_path, &older),
        Err(StageError::Update(UpdateError::ReplayedSerial { .. }))
    ));
}

#[cfg(windows)]
#[test]
fn a_file_held_for_a_moment_does_not_undo_the_update() {
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::time::Duration;

    let fixture = Fixture::new("held");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(fixture.install.join("bin/plumecord.dll"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
    });
    stage(
        &entries(&UPDATE),
        &mut |entry| content_of(entry.path.as_str()),
        &fixture.staging,
    )
    .unwrap()
    .commit(
        &fixture.install,
        &fixture.state_path,
        &new_state(&fixture.old),
    )
    .unwrap();
    release.join().unwrap();
    assert_eq!(
        read(&fixture.install, "bin/plumecord.dll").as_deref(),
        Some("dll2")
    );
}

#[cfg(windows)]
#[test]
fn files_still_in_use_never_block_the_next_update() {
    use std::os::windows::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    struct Running(Child);

    impl Running {
        fn new(exe: &Path) -> Self {
            Self(
                Command::new(exe)
                    .args(["-n", "30", "127.0.0.1"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap(),
            )
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let fixture = Fixture::new("in-use");
    let exe = fixture.install.join("stand-in.exe");
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let program = fs::read(system.join("System32").join("PING.EXE")).unwrap();
    let mut running = Vec::new();
    fs::write(&exe, &program).unwrap();
    for serial in 8..12 {
        running.push(Running::new(&exe));
        let entry = FileEntry {
            path: "stand-in.exe".parse().unwrap(),
            sha256: Sha256Hex::of(&program),
            size: program.len() as u64,
        };
        let mut next = fixture.old.clone();
        next.serial = serial;
        stage(&[entry], &mut |_| Ok(program.clone()), &fixture.staging)
            .unwrap()
            .commit(&fixture.install, &fixture.state_path, &next)
            .unwrap_or_else(|err| panic!("serial {serial}: {err}"));
        assert!(!fixture.install.join(".plumecord-old").exists());
    }
    drop(running);
    assert_eq!(
        recover(&fixture.install, &fixture.state_path).unwrap(),
        Recovery::Clean
    );
    assert!(!fixture.install.join(".plumecord-trash").exists());
}
