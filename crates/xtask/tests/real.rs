#![cfg(windows)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::{
    APP_PACK, Channel, FEATURES_PACK, KeyChanges, Manifest, TrustStore, asset_name, pack_files,
    recover, setup, verify_file,
};
use tempfile::TempDir;
use xtask::publish::{bundle, install};
use xtask::release::{build_manifest, sign_manifest, write_manifest};
use xtask::step::{self, CiKeys};

type Files = BTreeMap<String, Vec<u8>>;

const JOURNAL: &str = ".plumecord-pending";

#[derive(Default)]
struct Shown {
    files: Files,
    cut: Option<(String, usize)>,
    slow: bool,
    asked: Vec<String>,
}

struct World {
    dir: TempDir,
    old: PathBuf,
    old_exe: PathBuf,
    new_exe: PathBuf,
    first: TrustStore,
    trust: TrustStore,
    beta55: Manifest,
    manifest: Manifest,
    step: Manifest,
    assets: Files,
    shown: Arc<Mutex<Shown>>,
    url: String,
}

fn given(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

fn unpacked(from: &Path, to: &Path) {
    let json = fs::read(from.join("manifest.json")).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    for file in json["files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        let target = to.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(from.join(asset_name(&path.parse().unwrap())), target).unwrap();
    }
}

fn signed(dist: &Path, version: &str, serial: u64, pair: &KeyPair) -> PathBuf {
    let (files, release) = (dist.join("files"), dist.join("release"));
    fs::create_dir_all(&release).unwrap();
    let version = version.parse().unwrap();
    let keys = KeyChanges::default();
    let manifest =
        build_manifest(&files, Channel::Alpha, version, serial, Vec::new(), keys).unwrap();
    for entry in &manifest.files {
        let to = release.join(asset_name(&entry.path));
        fs::copy(files.join(entry.path.as_str()), to).unwrap();
    }
    sign_manifest(&write_manifest(&release, &manifest).unwrap(), &pair.sk).unwrap();
    release
}

fn answer(stream: &TcpStream, shown: &Mutex<Shown>) {
    let mut lines = BufReader::new(stream).lines();
    let Some(Ok(asked)) = lines.next() else {
        return;
    };
    while lines
        .next()
        .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
    {}
    let name = asked.split(' ').nth(1).unwrap()[1..].to_owned();
    let (body, end, slow) = {
        let mut shown = shown.lock().unwrap();
        shown.asked.push(name.clone());
        let body = shown.files.get(&name).cloned();
        let cut = shown.cut.as_ref().filter(|(cut, _)| *cut == name);
        (body, cut.map(|(_, end)| *end), shown.slow)
    };
    let status = if body.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let body = body.unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut stream = stream;
    let mut sent = stream.write_all(head.as_bytes());
    for part in body[..end.unwrap_or(body.len()).min(body.len())].chunks(1 << 18) {
        if sent.is_err() {
            return;
        }
        sent = stream.write_all(part);
        if slow {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn site() -> (Arc<Mutex<Shown>>, String) {
    let shown = Arc::new(Mutex::new(Shown::default()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shared = shown.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let shared = shared.clone();
            std::thread::spawn(move || answer(&stream, &shared));
        }
    });
    (shown, url)
}

fn loose(dir: &Path) -> Files {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            (name, fs::read(file.path()).unwrap())
        })
        .collect()
}

fn snapshot(home: &Path) -> Files {
    let mut found = Files::new();
    let mut open = vec![home.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(home).unwrap().display().to_string();
            if path.is_dir() {
                open.push(path);
            } else if name != "slow-line" {
                found.insert(name.replace('\\', "/"), fs::read(path).unwrap());
            }
        }
    }
    found
}

fn state(home: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(home.join("state.json")).unwrap()).unwrap()
}

const DROPPED: &str = "plugins/no-f1.wasm";

#[track_caller]
fn holds(home: &Path, manifest: &Manifest) {
    let extra = extra(home, manifest);
    assert!(extra.is_empty(), "{extra:?}");
}

#[track_caller]
fn extra(home: &Path, manifest: &Manifest) -> Vec<String> {
    let state = state(home);
    assert_eq!(state["serial"], manifest.serial);
    assert_eq!(state["version"], manifest.version.to_string());
    for entry in &manifest.files {
        verify_file(entry, &fs::read(home.join(entry.path.as_str())).unwrap()).unwrap();
    }
    snapshot(home)
        .into_iter()
        .filter(|(path, _)| {
            path != "state.json"
                && !manifest
                    .files
                    .iter()
                    .any(|entry| entry.path.as_str() == path)
        })
        .map(|(path, _)| path)
        .collect()
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pair = || KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let (primary, ci) = (pair(), pair());
        let ci_key = ci.pk.to_base64();
        let first = TrustStore::from_public_keys([primary.pk.to_base64()]).unwrap();
        let trust = TrustStore::from_public_keys([primary.pk.to_base64(), ci_key.clone()]).unwrap();

        let (old_dist, new_dist) = (dir.path().join("old"), dir.path().join("new"));
        unpacked(&given("OLD_RELEASE"), &old_dist.join("files"));
        let files = new_dist.join("files");
        unpacked(&given("OLD_RELEASE"), &files);
        fs::copy(given("NEW_LAUNCHER"), files.join("plumecord.exe")).unwrap();
        let mut dll = fs::read(files.join("plumecord.dll")).unwrap();
        dll.extend(b"newer");
        fs::write(files.join("plumecord.dll"), dll).unwrap();
        fs::remove_file(files.join(DROPPED)).unwrap();
        fs::write(files.join("plugins/brand-new.wasm"), "new").unwrap();
        let old = signed(&old_dist, "0.1.0-beta.55", 108, &primary);
        signed(&new_dist, "0.1.0-beta.57", 111, &ci);
        let keys = CiKeys {
            current: Some(&ci_key),
            revoked: &[],
        };
        let step = step::write(&old, &new_dist, keys, &trust, |path| {
            sign_manifest(path, &primary.sk)
        })
        .unwrap();
        let bundle = bundle(&new_dist, b"script", &trust).unwrap();
        let assets = bundle
            .files
            .iter()
            .map(|path| {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                (name, fs::read(path).unwrap())
            })
            .collect();

        let (old_exe, new_exe) = (dir.path().join("old.exe"), dir.path().join("new.exe"));
        fs::copy(old.join("plumecord.exe"), &old_exe).unwrap();
        fs::copy(given("NEW_LAUNCHER"), &new_exe).unwrap();
        let (shown, url) = site();
        let beta55 = fs::read(old.join("manifest.json")).unwrap();
        Self {
            dir,
            old,
            old_exe,
            new_exe,
            first,
            trust,
            beta55: serde_json::from_slice(&beta55).unwrap(),
            manifest: bundle.manifest,
            step,
            assets,
            shown,
            url,
        }
    }

    fn show(&self, files: Files) {
        *self.shown.lock().unwrap() = Shown {
            files,
            ..Shown::default()
        };
    }

    fn with(&self, name: &str, bytes: &[u8]) -> Files {
        let mut files = self.assets.clone();
        files.insert(name.to_owned(), bytes.to_vec());
        files
    }

    fn cut(&self, name: &str, end: usize) {
        self.show(self.assets.clone());
        self.shown.lock().unwrap().cut = Some((name.to_owned(), end));
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.shown.lock().unwrap().asked)
    }

    fn start(&self, launcher: &Path, url: &str, home: &Path) -> Child {
        Command::new(launcher)
            .arg("--take-update")
            .arg(home)
            .env("PLUMECORD_CHANNEL_URL", url)
            .env("LOCALAPPDATA", self.dir.path().join("local"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn take_at(&self, launcher: &Path, url: &str, home: &Path) -> String {
        let output = self.start(launcher, url, home).wait_with_output().unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn take(&self, launcher: &Path, home: &Path) -> String {
        self.take_at(launcher, &self.url, home)
    }

    fn refuses(&self, what: &str, launcher: &Path, home: &Path) {
        let before = snapshot(home);
        let said = self.take(launcher, home);
        println!("{what}: {said}");
        assert!(said.starts_with("refused: "), "{what}: {said}");
        assert_eq!(snapshot(home), before, "{what}");
    }

    fn beta55(&self, name: &str) -> PathBuf {
        let home = self.dir.path().join(name);
        install(&self.old, &home, &self.trust, &self.first).unwrap();
        home
    }

    fn stepped(&self, name: &str) -> PathBuf {
        let home = self.beta55(name);
        self.show(self.assets.clone());
        assert_eq!(
            self.take(&self.old_exe, &home),
            "Updated { launcher: true }"
        );
        holds(&home, &self.step);
        home
    }

    fn kill_while_writing(&self, launcher: &Path, home: &Path, after: Duration) -> bool {
        let mut run = self.start(launcher, &self.url, home);
        while !home.join(JOURNAL).exists() && run.try_wait().unwrap().is_none() {
            std::hint::spin_loop();
        }
        let began = Instant::now();
        while began.elapsed() < after {
            std::hint::spin_loop();
        }
        let _ = run.kill();
        run.wait().unwrap();
        let open = home.join(JOURNAL).exists();
        recover(home, &home.join("state.json")).unwrap();
        let state = state(home);
        let whole = [&self.beta55, &self.step, &self.manifest]
            .into_iter()
            .find(|manifest| state["serial"] == manifest.serial)
            .unwrap();
        let left: Vec<String> = extra(home, whole)
            .into_iter()
            .filter(|path| {
                !path.starts_with("staging/")
                    && !["state.json.tmp", ".plumecord-pending.tmp", DROPPED]
                        .contains(&path.as_str())
            })
            .collect();
        assert!(left.is_empty(), "{left:?}");
        open
    }
}

fn the_step_changes_only_the_launcher(world: &World) {
    let home = world.beta55("step");
    let before = snapshot(&home);
    world.show(world.assets.clone());
    println!("beta.55: {}", world.take(&world.old_exe, &home));
    let step = ["manifest.json", "manifest.json.minisig", "plumecord.exe"];
    assert_eq!(world.asked(), step);
    let after = snapshot(&home);
    let changed: Vec<&String> = after
        .iter()
        .filter(|(path, bytes)| before.get(*path) != Some(bytes))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(changed, ["plumecord.exe", "state.json"]);
    holds(&home, &world.step);
    assert_eq!(state(&home)["trust"].as_array().unwrap().len(), 2);
    assert_eq!(world.take(&world.old_exe, &home), "Current");
    assert_eq!(snapshot(&home), after);

    world.asked();
    println!("its new launcher: {}", world.take(&world.new_exe, &home));
    let packs = [
        "update.json",
        "update.json.minisig",
        APP_PACK,
        FEATURES_PACK,
    ];
    assert_eq!(world.asked(), packs);
    holds(&home, &world.manifest);
    assert_eq!(world.take(&world.new_exe, &home), "Current");
    world.refuses(
        "beta.55's launcher in a newer install",
        &world.old_exe,
        &home,
    );
}

fn beta55_refuses_a_step_that_is_not_right(world: &World) {
    let home = world.beta55("bad-step");
    let exe = &world.assets["plumecord.exe"];
    let mut swapped = exe.clone();
    swapped[4096] ^= 1;
    for (what, name, bytes) in [
        ("step, launcher swapped", "plumecord.exe", &swapped[..]),
        ("step, launcher cut", "plumecord.exe", &exe[..exe.len() / 2]),
        ("step, other manifest", "manifest.json", b"{}"),
    ] {
        world.show(world.with(name, bytes));
        world.refuses(what, &world.old_exe, &home);
    }
    for end in [0, 1 << 20] {
        world.cut("plumecord.exe", end);
        let what = format!("step, line gone after {end} bytes");
        world.refuses(&what, &world.old_exe, &home);
    }
    world.show(world.assets.clone());
    let said = world.take(&world.old_exe, &home);
    assert!(said.starts_with("Updated"), "{said}");
    holds(&home, &world.step);
}

fn the_stepped_install_stays_whole_without_the_rest(world: &World) {
    let home = world.stepped("waiting");
    let before = snapshot(&home);
    let nobody = world.take_at(&world.new_exe, "http://127.0.0.1:9", &home);
    println!("no network: {nobody}");
    assert!(nobody.starts_with("refused: "));
    for (what, files) in [
        ("nothing published", Files::new()),
        ("only beta.55's release", loose(&world.old)),
    ] {
        world.show(files);
        let said = world.take(&world.new_exe, &home);
        println!("{what}: {said}");
        assert_eq!(said, "NoChannel");
        assert_eq!(snapshot(&home), before);
    }

    let app = &world.assets[APP_PACK];
    let mut inside = setup::unpack(app).unwrap();
    inside.insert("..\\evil.exe".to_owned(), b"MZ evil".to_vec());
    inside.insert("state.json".to_owned(), b"{}".to_vec());
    let foreign = pack_files(&inside);
    let mut dll = inside["plumecord.dll"].clone();
    dll[4096] ^= 1;
    inside.insert("plumecord.dll".to_owned(), dll);
    for (what, bytes) in [
        ("pack cut", app[..app.len() / 2].to_vec()),
        ("pack swapped", pack_files(&inside)),
        ("pack too large", vec![0; 80 << 20]),
        ("the other pack", world.assets[FEATURES_PACK].clone()),
    ] {
        world.show(world.with(APP_PACK, &bytes));
        world.refuses(what, &world.new_exe, &home);
    }
    for (name, end) in [
        (APP_PACK, 0),
        (APP_PACK, 1 << 20),
        (APP_PACK, 16 << 20),
        (FEATURES_PACK, 1 << 20),
    ] {
        world.cut(name, end);
        let what = format!("{name}, line gone after {end} bytes");
        world.refuses(&what, &world.new_exe, &home);
    }

    world.show(world.with(APP_PACK, &foreign));
    let said = world.take(&world.new_exe, &home);
    holds(&home, &world.manifest);
    println!("foreign files in the pack: {said}, nothing but the listed files is there");
    assert!(!world.dir.path().join("evil.exe").exists());
}

fn a_running_launcher_replaces_itself_and_the_next_start_clears_it(world: &World) {
    let home = world.beta55("own-folder");
    let own = home.join("plumecord.exe");
    world.show(world.assets.clone());
    for (serial, manifest) in [(109, &world.step), (111, &world.manifest)] {
        let said = world.take(&own, &home);
        assert!(said.starts_with("Updated"), "{said}");
        assert_eq!(state(&home)["serial"], serial);
        let left: Vec<String> = snapshot(&home)
            .into_keys()
            .filter(|path| path.starts_with(".plumecord-"))
            .collect();
        recover(&home, &home.join("state.json")).unwrap();
        holds(&home, manifest);
        println!("replaced itself up to serial {serial}, left {left:?}, gone at the next start");
    }
}

fn a_killed_download_is_made_up_for(world: &World) {
    for round in 0..15_u64 {
        let home = world.stepped("downloading");
        world.shown.lock().unwrap().slow = true;
        let mut run = world.start(&world.new_exe, &world.url, &home);
        std::thread::sleep(Duration::from_millis(round * 40));
        let _ = run.kill();
        run.wait().unwrap();
        let said = world.take(&world.new_exe, &home);
        assert!(
            said.starts_with("Updated") || said == "Current",
            "{round}: {said}"
        );
        holds(&home, &world.manifest);
        fs::remove_dir_all(home).unwrap();
    }
    println!("killed 15 times while it downloads");
}

fn a_killed_update_ends_whole(world: &World) {
    let (mut open, mut dropped) = ([0, 0], 0);
    for round in 0..40_u64 {
        let after = Duration::from_micros(round % 20 * 250);
        let home = world.beta55("killed");
        world.show(world.assets.clone());
        let left = world.kill_while_writing(&world.old_exe, &home, after);
        open[0] += usize::from(left);
        let said = world.take(&world.old_exe, &home);
        assert!(
            said.starts_with("Updated") || said == "Current",
            "{round}: {said}"
        );
        holds(&home, &world.step);

        let left = world.kill_while_writing(&world.new_exe, &home, after);
        open[1] += usize::from(left);
        let said = world.take(&world.new_exe, &home);
        assert!(
            said.starts_with("Updated") || said == "Current",
            "{round}: {said}"
        );
        let left = extra(&home, &world.manifest);
        assert!(
            left.is_empty() || (said == "Current" && left == [DROPPED]),
            "{round}: {left:?}"
        );
        dropped += left.len();
        fs::remove_dir_all(home).unwrap();
    }
    println!(
        "killed 40 times in the step and 40 times after it, {} and {} of them in the middle of writing, a dropped plugin stayed unlisted {dropped} times",
        open[0], open[1]
    );
    assert!(open[0] > 5 && open[1] > 5, "too few kills hit the writing");
}

#[test]
#[ignore = "starts the launchers named in OLD_RELEASE and NEW_LAUNCHER"]
fn real_launchers_cross_the_step_and_refuse_what_is_wrong() {
    let world = World::new();
    the_step_changes_only_the_launcher(&world);
    beta55_refuses_a_step_that_is_not_right(&world);
    the_stepped_install_stays_whole_without_the_rest(&world);
    a_running_launcher_replaces_itself_and_the_next_start_clears_it(&world);
    a_killed_download_is_made_up_for(&world);
    a_killed_update_ends_whole(&world);
}
