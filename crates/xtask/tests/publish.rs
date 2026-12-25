use std::fs;
use std::path::{Path, PathBuf};

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::pinned::{BACKUP, CI, PRIMARY, UNSET};
use plumecord_update::{
    APP_PACK, Channel, DiscordBuilds, FEATURES_PACK, KeyChanges, Sha256Hex, TrustStore, asset_name,
    pack_files, published_name, setup,
};
use semver::Version;
use xtask::XtaskError;
use xtask::publish::{
    Bundle, INSTALL, MANIFEST, SIGNATURE, SUMS, bundle, fetch, follow, install, news, page, serve,
    try_updates, upload,
};
use xtask::release::{SETUP_NAME, build_manifest, sign_manifest, write_manifest};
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
const NEW: [(&str, &str); 4] = [
    ("plumecord.exe", NEW_LAUNCHER),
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
    assert_eq!(
        names,
        [
            SETUP_NAME,
            INSTALL,
            "source-0.1.0-beta.2.zip",
            SUMS,
            APP_PACK,
            FEATURES_PACK,
            "update.json",
            "update.json.minisig",
        ]
    );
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
fn a_release_carries_the_published_step_unchanged() {
    let (dir, keys) = (tempfile::tempdir().unwrap(), keys());
    let old = made(&dir.path().join("old"), "0.1.0-beta.1", 1, &OLD, &keys);
    let first = dir.path().join("first");
    let loose = |name: &str, _| {
        fs::read(old.join(name)).map_err(|_| XtaskError::Build(format!("{name} is missing")))
    };
    made(&first, "0.1.0-beta.2", step::SERIAL + 1, &NEW, &keys);
    let missing = step::settle(&first, CiKeys::default(), &keys.trust, &mut { loose }).unwrap_err();
    assert!(
        missing.to_string().contains("cargo xtask step"),
        "{missing}"
    );
    stepped(&first, &old, &keys);
    step::settle(&first, CiKeys::default(), &keys.trust, &mut { loose }).unwrap();

    let served = |name: &str, _| {
        fs::read(first.join(step::STEP).join(name))
            .map_err(|_| XtaskError::Build(format!("{name} is missing")))
    };
    let later = dir.path().join("later");
    fs::create_dir_all(&later).unwrap();
    step::settle(&later, CiKeys::default(), &keys.trust, &mut { served }).unwrap();
    for name in step::FILES {
        let copy = later.join(step::STEP).join(name);
        assert_eq!(
            fs::read(&copy).unwrap(),
            fs::read(first.join(step::STEP).join(name)).unwrap()
        );
        fs::write(&copy, "other").unwrap();
        assert!(
            step::settle(&later, CiKeys::default(), &keys.trust, &mut { served }).is_err(),
            "{name}"
        );
        fs::remove_file(&copy).unwrap();
        step::settle(&later, CiKeys::default(), &keys.trust, &mut { served }).unwrap();
    }
    for gone in step::FILES {
        let without = |name: &str, cap| {
            if name == gone {
                Err(XtaskError::Build(format!("{name} is missing")))
            } else {
                served(name, cap)
            }
        };
        assert!(
            step::settle(&later, CiKeys::default(), &keys.trust, &mut { without }).is_err(),
            "{gone}"
        );
    }

    let other = made(
        &dir.path().join("other"),
        "0.1.0-beta.1+compat.2",
        2,
        &NEW,
        &keys,
    );
    let moved = |name: &str, _| {
        fs::read(other.join(name)).map_err(|_| XtaskError::Build(format!("{name} is missing")))
    };
    let stale = step::settle(&first, CiKeys::default(), &keys.trust, &mut { moved }).unwrap_err();
    assert!(stale.to_string().contains("was not made from"), "{stale}");

    made(
        &first,
        "0.1.0-beta.2",
        step::SERIAL,
        &[("plumecord.exe", "MZ 1")],
        &keys,
    );
    assert!(bundle(&first, b"script", &keys.trust).is_err());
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
    let text = page(&bundle, &builds, "abc", None, &news);
    assert!(text.contains(
        "\nWorks with Discord Stable 2.0.1, 2.0.2 and Canary 2.0.3. Built from commit abc.\n"
    ));
    assert!(text.starts_with(
        "<a href=\"https://github.com/niccsprojects/plumecord/releases/download/v0.1.0-beta.2/Plumecord-Setup.exe\"><img src=\"https://raw.githubusercontent.com/niccsprojects/plumecord/main/.github/images/download.svg\""
    ));
    assert!(text.contains("\n- One thing\n- Another\n"));
    assert!(text.contains("the only file you need") && text.contains("**Keep anyway**"));
    assert!(text.contains(&bundle.setup_hash) && text.contains("commit abc"));
    assert!(text.contains("`source-0.1.0-beta.2.zip` is the source code"));
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/images");
    assert!(images.join("download.svg").is_file());
    assert!(!text.contains("gh attestation"));
    let on_github = page(&bundle, &builds, "abc", Some(7), &news);
    assert!(on_github.contains(
        "built these files from commit abc in [this run](https://github.com/niccsprojects/plumecord/actions/runs/7)."
    ));
    assert!(on_github.contains(
        ".Hash`\n\nGitHub built this file from the public code. With the [GitHub CLI](https://cli.github.com) you can check that\n\n```\ngh attestation verify Plumecord-Setup.exe -R niccsprojects/plumecord\n```\n\n</details>\n"
    ));
    assert!(!on_github.lines().any(|line| line.starts_with(' ')));
    fs::remove_file(dir.path().join("source-0.1.0-beta.2.zip")).unwrap();
    let bundle = xtask::publish::bundle(dir.path(), b"script", &keys.trust).unwrap();
    assert!(page(&bundle, &builds, "abc", None, &news).contains(
        "The source code is with [0.1.0-beta.2](https://github.com/niccsprojects/plumecord/releases/tag/v0.1.0-beta.2)."
    ));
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
