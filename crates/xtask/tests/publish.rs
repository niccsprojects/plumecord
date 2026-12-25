use std::fs;
use std::path::{Path, PathBuf};

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::pinned::{BACKUP, CI, PRIMARY, UNSET};
use plumecord_update::{
    Channel, DiscordBuilds, KeyChanges, Sha256Hex, TrustStore, asset_name, setup,
};
use semver::Version;
use xtask::XtaskError;
use xtask::publish::{
    Bundle, INSTALL, MANIFEST, SIGNATURE, SUMS, bundle, fetch, news, page, serve, try_updates,
    upload,
};
use xtask::release::{SETUP_NAME, build_manifest, sign_manifest, write_manifest};

struct Keys {
    pair: KeyPair,
    trust: TrustStore,
}

fn keys() -> Keys {
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let trust = TrustStore::from_public_keys([pair.pk.to_base64()]).unwrap();
    Keys { pair, trust }
}

fn made(dist: &Path, version: &str, serial: u64, files: &[(&str, &str)], keys: &Keys) -> PathBuf {
    let (tree, release) = (dist.join("files"), dist.join("release"));
    fs::create_dir_all(&release).unwrap();
    for (path, text) in files {
        let path = tree.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let version: Version = version.parse().unwrap();
    let manifest = build_manifest(
        &tree,
        Channel::Alpha,
        version.clone(),
        serial,
        Vec::new(),
        KeyChanges::default(),
    )
    .unwrap();
    for entry in &manifest.files {
        fs::copy(
            tree.join(entry.path.as_str()),
            release.join(asset_name(&entry.path)),
        )
        .unwrap();
    }
    let path = write_manifest(&release, &manifest).unwrap();
    sign_manifest(&path, &keys.pair.sk).unwrap();
    fs::write(
        dist.join(format!("Plumecord-{version}-source.zip")),
        "source",
    )
    .unwrap();
    release
}

const OLD: [(&str, &str); 4] = [
    ("plumecord.exe", "MZ launcher 1"),
    ("plumecord.dll", "MZ loader"),
    ("plugins/gone.wasm", "gone"),
    ("discord-builds.json", "{}"),
];
const NEW: [(&str, &str); 4] = [
    ("plumecord.exe", "MZ launcher 2"),
    ("plumecord.dll", "MZ loader"),
    ("plugins/new.wasm", "new"),
    ("discord-builds.json", "{}"),
];

fn names(bundle: &Bundle) -> Vec<String> {
    bundle
        .files
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_bundle_ends_with_the_manifest_and_its_signature() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    made(dir.path(), "0.1.0-beta.2", 2, &NEW, &keys);
    let bundle = bundle(dir.path(), b"script", &keys.trust).unwrap();
    let names = names(&bundle);
    assert_eq!(names[names.len() - 2..], [MANIFEST, SIGNATURE]);
    for name in [
        SETUP_NAME,
        INSTALL,
        SUMS,
        "Plumecord-0.1.0-beta.2-source.zip",
        "plumecord.exe",
        "plugins_2Fnew.wasm",
    ] {
        assert!(names.iter().any(|listed| listed == name), "{name}");
    }
    let packed = fs::read(bundle.file(SETUP_NAME).unwrap()).unwrap();
    assert_eq!(bundle.setup_hash, Sha256Hex::of(&packed).to_string());
    assert!(setup::unpack(&packed).unwrap().contains_key(MANIFEST));
    let sums = fs::read_to_string(bundle.file(SUMS).unwrap()).unwrap();
    assert!(sums.starts_with(&format!("{}  {SETUP_NAME}\n", bundle.setup_hash)));

    fs::write(dir.path().join("release/plumecord.dll"), "MZ other").unwrap();
    assert!(xtask::publish::bundle(dir.path(), b"script", &keys.trust).is_err());
}

#[test]
fn a_fresh_install_and_older_ones_take_the_update() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    let old = made(&dir.path().join("old"), "0.1.0-beta.1", 1, &OLD, &keys);
    let same = made(&dir.path().join("same"), "0.1.0-beta.3", 2, &OLD, &keys);
    let new = dir.path().join("new");
    made(&new, "0.1.0-beta.2", 2, &NEW, &keys);
    let bundle = bundle(&new, b"script", &keys.trust).unwrap();
    let url = serve(&bundle).unwrap();
    let scratch = dir.path().join("check");
    try_updates(&bundle, &[old], &scratch, &url, &keys.trust).unwrap();
    for home in ["fresh", "previous-0"] {
        let home = scratch.join(home);
        assert_eq!(
            fs::read_to_string(home.join("plumecord.exe")).unwrap(),
            "MZ launcher 2"
        );
        assert!(home.join("plugins/new.wasm").is_file());
        assert!(!home.join("plugins/gone.wasm").exists());
    }
    assert!(try_updates(&bundle, &[same], &scratch, &url, &keys.trust).is_err());

    let exe = bundle.file("plumecord.exe").unwrap();
    fs::write(exe, "MZ swapped 22").unwrap();
    assert!(try_updates(&bundle, &[], &scratch, &url, &keys.trust).is_err());
}

#[test]
fn the_local_server_has_the_folders_of_github() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    made(dir.path(), "0.1.0-beta.2+compat.9", 9, &NEW, &keys);
    let url = serve(&bundle(dir.path(), b"script", &keys.trust).unwrap()).unwrap();
    for folder in ["latest/download", "download/v0.1.0-beta.2%2Bcompat.9"] {
        assert_eq!(
            fetch(&format!("{url}/{folder}/{INSTALL}")).unwrap(),
            b"script"
        );
    }
    for missing in ["latest/download/other", "download/v0.1.0/install.ps1"] {
        assert!(fetch(&format!("{url}/{missing}")).is_err(), "{missing}");
    }
}

#[test]
fn the_release_page_starts_with_the_download() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    made(dir.path(), "0.1.0-beta.2", 2, &NEW, &keys);
    let bundle = bundle(dir.path(), b"script", &keys.trust).unwrap();
    let news = news("\u{feff}- One thing\n\n  Another\r\n").unwrap();
    assert_eq!(news, ["One thing", "Another"]);
    let builds = DiscordBuilds {
        stable: vec![Version::new(2, 0, 1), Version::new(2, 0, 2)],
        canary: vec![Version::new(2, 0, 3)],
        ..DiscordBuilds::default()
    };
    let text = page(&bundle, &builds, Some("abc"), &news);
    assert!(text.contains(
        "\nWorks with Discord Stable 2.0.1, 2.0.2 and Canary 2.0.3. Built from commit abc.\n"
    ));
    assert!(text.starts_with(
        "### [Download for Windows](https://github.com/niccsprojects/plumecord/releases/download/v0.1.0-beta.2/Plumecord-Setup.exe)\n"
    ));
    assert!(text.contains("\n- One thing\n- Another\n"));
    assert!(text.contains(&bundle.setup_hash) && text.contains("commit abc"));
    assert!(text.contains("`Plumecord-0.1.0-beta.2-source.zip` is the source code"));
    assert!(!text.lines().any(|line| line.starts_with(' ')), "{text}");
}

#[test]
fn notes_are_plain_lines() {
    assert!(news(" \n\n").is_err());
    assert!(news("# New").is_err());
    assert!(news("Faster \u{2014} much").is_err());
}

struct Hub<'a> {
    bundle: &'a Bundle,
    calls: Vec<String>,
    listed: &'static str,
    breaks: &'static str,
    spoilt: bool,
}

impl Hub<'_> {
    fn answer(&mut self, args: &[String]) -> Result<String, XtaskError> {
        let call = args.join(" ");
        self.calls.push(call.clone());
        if !self.breaks.is_empty() && call.contains(self.breaks) {
            return Err(XtaskError::Build("gone".to_owned()));
        }
        if call.starts_with("release list") {
            return Ok(self.listed.to_owned());
        }
        if call.starts_with("release view") {
            let lines: Vec<String> = self
                .bundle
                .files
                .iter()
                .skip(usize::from(self.spoilt))
                .map(|path| {
                    let hash = Sha256Hex::of(&fs::read(path).unwrap());
                    let name = path.file_name().unwrap().to_string_lossy();
                    format!("{name} uploaded sha256:{hash}")
                })
                .collect();
            return Ok(lines.join("\n"));
        }
        Ok(if call.contains("releases/latest") {
            "v0.1.0-beta.2\n".to_owned()
        } else {
            String::new()
        })
    }

    fn live(&self) -> bool {
        self.calls.iter().any(|call| call.contains("--draft=false"))
    }
}

#[test]
fn a_release_goes_live_only_when_it_is_whole() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    made(dir.path(), "0.1.0-beta.2", 2, &NEW, &keys);
    let bundle = bundle(dir.path(), b"script", &keys.trust).unwrap();
    let run = |listed, breaks, spoilt| {
        let mut hub = Hub {
            bundle: &bundle,
            calls: Vec::new(),
            listed,
            breaks,
            spoilt,
        };
        let result = upload(&bundle, Some("abc"), "o/r", &mut |args| hub.answer(args));
        (result, hub)
    };

    let (result, hub) = run("v0.1.0-beta.1 false\n", "", false);
    result.unwrap();
    let at = |part: &str| hub.calls.iter().position(|call| call.contains(part));
    let last = hub
        .calls
        .iter()
        .rposition(|call| call.starts_with("release upload"))
        .unwrap();
    assert!(hub.calls[last].contains(MANIFEST) && hub.calls[last].contains(SIGNATURE));
    assert_eq!(at(MANIFEST), Some(last));
    assert!(at("commits/abc") < at("release create"));
    assert!(hub.calls[at("release create").unwrap()].contains("--draft"));
    assert!(hub.calls[at("release create").unwrap()].contains("--target abc"));
    assert!(last < at("release view").unwrap() && at("release view") < at("--draft=false"));

    for breaks in [
        "commits/",
        "release list",
        "release create",
        SIGNATURE,
        "release view",
    ] {
        let (result, hub) = run("", breaks, false);
        assert!(result.is_err() && !hub.live(), "{breaks}");
    }
    let (result, hub) = run("", "", true);
    assert!(result.is_err() && !hub.live());
    let (result, hub) = run("v0.1.0-beta.2 false\n", "", false);
    assert!(result.is_err() && hub.calls.len() == 2);
    let (result, hub) = run("v0.1.0-beta.2 true\n", "", false);
    assert!(result.is_ok() && hub.live());
    assert!(!hub.calls.iter().any(|call| call.contains("release create")));
}

#[test]
fn the_install_script_trusts_the_pinned_keys_and_is_plain() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = fs::read_to_string(root.join(INSTALL)).unwrap();
    assert!(script.is_ascii());
    for key in [PRIMARY, BACKUP, CI]
        .into_iter()
        .filter(|key| *key != UNSET)
    {
        assert!(script.contains(key), "{key}");
    }
    assert_eq!(script.matches("RWS").count(), 2 + usize::from(CI != UNSET));
}
