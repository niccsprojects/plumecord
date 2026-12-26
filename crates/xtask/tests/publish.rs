use std::fs;
use std::path::{Path, PathBuf};

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::pinned::{BACKUP, CI, PRIMARY, UNSET};
use plumecord_update::{
    APP_PACK, Channel, DiscordBuilds, KeyChanges, Sha256Hex, TrustStore, asset_name, pack_files,
    published_name,
};
use semver::Version;
use xtask::XtaskError;
use xtask::publish::{
    Bundle, INSTALL, MANIFEST, SIGNATURE, bundle, follow, install, page, serve, try_updates, upload,
};
use xtask::release::{build_manifest, sign_manifest, write_manifest};
use xtask::step::{self, CiKeys};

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
    fs::write(dist.join(format!("source-{version}.zip")), "source").unwrap();
    release
}

const OLD: [(&str, &str); 4] = [
    ("plumecord.exe", "MZ launcher 1"),
    ("plumecord.dll", "MZ loader"),
    ("plugins/gone.wasm", "gone"),
    ("discord-builds.json", "{}"),
];
const NEW_LAUNCHER: &str = "MZ launcher 2 reads update-app.pack";
const NEWER: [(&str, &str); 4] = [
    ("plumecord.exe", "MZ launcher 3 reads update-app.pack"),
    ("plumecord.dll", "MZ loader"),
    ("plugins/new.wasm", "newer"),
    ("discord-builds.json", "{}"),
];
const NEW: [(&str, &str); 4] = [
    ("plumecord.exe", NEW_LAUNCHER),
    ("plumecord.dll", "MZ loader"),
    ("plugins/new.wasm", "new"),
    ("discord-builds.json", "{}"),
];

#[test]
fn a_fresh_install_and_older_ones_take_the_update() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    let old = made(&dir.path().join("old"), "0.1.0-beta.1", 1, &OLD, &keys);
    let same = made(&dir.path().join("same"), "0.1.0-beta.3", 2, &OLD, &keys);
    let new = dir.path().join("new");
    let bundle = stepped(&new, &old, &keys);
    let url = serve(&bundle).unwrap();
    let scratch = dir.path().join("check");
    try_updates(&bundle, &[old], &scratch, &url, &keys.trust, &keys.trust).unwrap();
    for home in ["fresh", "previous-0"] {
        let home = scratch.join(home);
        assert_eq!(
            fs::read_to_string(home.join("plumecord.exe")).unwrap(),
            NEW_LAUNCHER
        );
        assert!(home.join("plugins/new.wasm").is_file());
        assert!(!home.join("plugins/gone.wasm").exists());
    }
    assert!(try_updates(&bundle, &[same], &scratch, &url, &keys.trust, &keys.trust).is_err());

    let pack = bundle.file(APP_PACK).unwrap();
    let swapped = [
        ("plumecord.dll", "MZ swapped"),
        ("plumecord.exe", NEW_LAUNCHER),
    ];
    let swapped = swapped.map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()));
    fs::write(pack, pack_files(&swapped.into())).unwrap();
    assert!(try_updates(&bundle, &[], &scratch, &url, &keys.trust, &keys.trust).is_err());
}

fn stepped(dir: &Path, from: &Path, keys: &Keys) -> xtask::publish::Bundle {
    made(dir, "0.1.0-beta.2", step::SERIAL + 1, &NEW, keys);
    step::write(from, dir, CiKeys::default(), &keys.trust, |path| {
        sign_manifest(path, &keys.pair.sk)
    })
    .unwrap();
    bundle(dir, b"script", &keys.trust).unwrap()
}

#[test]
fn an_older_install_crosses_the_step_and_only_its_launcher_changes_there() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    let old = made(&dir.path().join("old"), "0.1.0-beta.1", 1, &OLD, &keys);
    let bundle = stepped(&dir.path().join("new"), &old, &keys);
    assert_eq!(bundle.files.len(), 11);
    let text = page(
        &bundle,
        &DiscordBuilds::default(),
        "abc",
        None,
        &["One".to_owned()],
    );
    assert!(text.contains("only there so that 0.1.0-beta.1 can update"));

    let url = serve(&bundle).unwrap();
    let home = dir.path().join("home");
    install(&old, &home, &keys.trust, &keys.trust).unwrap();
    follow(&url, &home, &keys.trust, false).unwrap();
    let text = |path: &str| fs::read_to_string(home.join(path)).unwrap();
    assert_eq!(text("plumecord.exe"), NEW_LAUNCHER);
    assert_eq!(text("plugins/gone.wasm"), "gone");
    assert!(!home.join("plugins/new.wasm").exists());
    let state: serde_json::Value = serde_json::from_str(&text("state.json")).unwrap();
    assert_eq!(state["serial"], step::SERIAL);
    assert_eq!(state["version"], "0.1.0-beta.1");

    follow(&url, &home, &keys.trust, true).unwrap();
    assert_eq!(text("plugins/new.wasm"), "new");
    assert!(!home.join("plugins/gone.wasm").exists());
    let after = text("state.json");
    assert!(follow(&url, &home, &keys.trust, false).is_err());
    assert_eq!(text("state.json"), after);

    let scratch = dir.path().join("check");
    try_updates(&bundle, &[old], &scratch, &url, &keys.trust, &keys.trust).unwrap();
}

#[test]
fn an_install_that_skipped_versions_learns_the_ci_key_in_the_step() {
    let (dir, primary, ci) = (tempfile::tempdir().unwrap(), keys(), keys());
    let old = made(&dir.path().join("old"), "0.1.0-beta.1", 1, &OLD, &primary);
    let ci_key = ci.pair.pk.to_base64();
    let both = TrustStore::from_public_keys([primary.pair.pk.to_base64(), ci_key.clone()]).unwrap();
    for (name, key) in [("with", Some(ci_key.as_str())), ("without", None)] {
        let new = dir.path().join(name);
        made(&new, "0.1.0-beta.3", step::SERIAL + 2, &NEW, &ci);
        let current = |current| CiKeys {
            current,
            revoked: &[],
        };
        step::write(&old, &new, current(key), &both, |path| {
            sign_manifest(path, &primary.pair.sk)
        })
        .unwrap();
        let fits = |keys| step::check(&new.join(step::STEP), keys, &both).is_ok();
        assert_eq!(fits(current(Some(&ci_key))), key.is_some());
        assert_eq!(fits(current(None)), key.is_none());
        assert!(!fits(current(Some("another"))));
        let revoked = [ci_key.as_str()];
        assert!(fits(CiKeys {
            current: None,
            revoked: &revoked
        }));
        assert!(!fits(CiKeys {
            current: Some("another"),
            revoked: &revoked
        }));
        let url = serve(&bundle(&new, b"script", &both).unwrap()).unwrap();
        let home = dir.path().join(format!("home-{name}"));
        install(&old, &home, &primary.trust, &primary.trust).unwrap();
        follow(&url, &home, &primary.trust, false).unwrap();
        let arrives = follow(&url, &home, &primary.trust, true);
        assert_eq!(arrives.is_ok(), key.is_some(), "{arrives:?}");
        assert_eq!(home.join("plugins/new.wasm").is_file(), key.is_some());
    }
}

#[test]
fn a_step_that_names_a_stolen_key_can_be_replaced() {
    let (dir, main, ci) = (tempfile::tempdir().unwrap(), keys(), keys());
    let stolen = ci.pair.pk.to_base64();
    let both = TrustStore::from_public_keys([main.pair.pk.to_base64(), stolen.clone()]).unwrap();
    let old = made(&dir.path().join("old"), "0.1.0-beta.1", 1, &OLD, &main);
    let (first, next) = (dir.path().join("first"), dir.path().join("next"));
    let before = CiKeys {
        current: Some(&stolen),
        revoked: &[],
    };
    let list = [stolen.as_str()];
    let after = CiKeys {
        current: None,
        revoked: &list,
    };
    let write = |dist: &Path, ci: CiKeys<'_>, by: &Keys| {
        step::write(&old, dist, ci, &both, |path| {
            sign_manifest(path, &by.pair.sk)
        })
    };
    made(&first, "0.1.0-beta.2", step::SERIAL + 1, &NEW, &main);
    assert!(write(&first, before, &ci).is_err());
    write(&first, before, &main).unwrap();
    let served = |name: &str, _| {
        fs::read(first.join(step::STEP).join(name))
            .map_err(|_| XtaskError::Build(format!("{name} is missing")))
    };

    made(&next, "0.1.0-beta.3", step::SERIAL + 2, &NEWER, &main);
    write(&next, after, &main).unwrap();
    assert!(step::settle(&next, before, &both, &mut { served }).is_err());
    step::settle(&next, after, &main.trust, &mut { served }).unwrap();
    let step = step::open(&next.join(step::STEP), &main.trust).unwrap();
    assert_eq!(step.keys.add, Vec::<String>::new());

    let url = serve(&bundle(&next, b"script", &main.trust).unwrap()).unwrap();
    let home = dir.path().join("home");
    install(&old, &home, &main.trust, &main.trust).unwrap();
    follow(&url, &home, &main.trust, false).unwrap();
    let state = fs::read_to_string(home.join("state.json")).unwrap();
    assert!(!state.contains(&stolen));
    follow(&url, &home, &main.trust, true).unwrap();

    let replaced = |name: &str, _| {
        fs::read(next.join(step::STEP).join(name))
            .map_err(|_| XtaskError::Build(format!("{name} is missing")))
    };
    let later = dir.path().join("later");
    fs::create_dir_all(&later).unwrap();
    step::settle(&later, after, &main.trust, &mut { replaced }).unwrap();

    let fresh = keys().pair.pk.to_base64();
    let renewed = CiKeys {
        current: Some(&fresh),
        revoked: &list,
    };
    made(&later, "0.1.0-beta.4", step::SERIAL + 3, &NEWER, &main);
    assert!(step::settle(&later, renewed, &main.trust, &mut { replaced }).is_err());
    write(&later, renewed, &main).unwrap();
    step::settle(&later, renewed, &main.trust, &mut { replaced }).unwrap();

    let other = made(&dir.path().join("other"), "0.1.0-beta.1", 2, &NEW, &main);
    made(&next, "0.1.0-beta.3", step::SERIAL + 2, &NEWER, &main);
    step::write(&other, &next, after, &both, |path| {
        sign_manifest(path, &main.pair.sk)
    })
    .unwrap();
    assert!(step::settle(&next, after, &main.trust, &mut { served }).is_err());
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
    let (manifest, signature) = (published_name(MANIFEST), published_name(SIGNATURE));
    assert!(hub.calls[last].contains(manifest) && hub.calls[last].contains(signature));
    assert_eq!(at(manifest), Some(last));
    assert!(at("commits/abc") < at("release create"));
    assert!(hub.calls[at("release create").unwrap()].contains("--draft"));
    assert!(hub.calls[at("release create").unwrap()].contains("--target abc"));
    assert!(last < at("release view").unwrap() && at("release view") < at("--draft=false"));

    for breaks in [
        "commits/",
        "release list",
        "release create",
        published_name(SIGNATURE),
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
    assert_eq!(
        script.matches("        'RW").count(),
        2 + usize::from(CI != UNSET)
    );
}
