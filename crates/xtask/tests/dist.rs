use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use plumecord_manifest::{Backend, Index, Status, build_index, parse};
use plumecord_update::{Channel, TrustStore};
use semver::Version;
use xtask::dist::{cross_check, dist, load_modules, plugin_allowlist};
use xtask::{DistArgs, XtaskError};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_index() -> Index {
    load_modules(&root().join("modules")).unwrap_or_else(|err| panic!("{err}"))
}

#[test]
fn declared_grants_match_plugin_source() {
    let index = repo_index();
    cross_check(&index, &plugins()).unwrap_or_else(|err| panic!("{err}"));
    let mut stripped = index;
    let backend = stripped
        .modules
        .iter_mut()
        .flat_map(|module| &mut module.toggles)
        .find_map(|toggle| match &mut toggle.backend {
            Backend::SunbirdPlugin { name, grants } if name == "no-telemetry" => Some(grants),
            _ => None,
        })
        .expect("no-telemetry backs a toggle");
    backend.clear();
    let err = cross_check(&stripped, &plugins()).unwrap_err();
    assert!(err.to_string().contains("no-telemetry"), "{err}");
}

fn paid_index(paid: bool) -> Index {
    let flags = if paid {
        "risk = [\"account-risk\"]\ndefault = false\npaid-unlock = true"
    } else {
        "risk = [\"cosmetic\"]\ndefault = false"
    };
    let toml = format!(
        "id = \"streaming\"\nname = \"Streaming\"\nsummary = \"Streaming\"\ntier = \"P2\"\n\
         version = \"0.1.0\"\nauthors = []\n\n[[toggle]]\nid = \"StreamPlus\"\n\
         title = \"Stream plus\"\ndescription = \"Better streams\"\n{flags}\n\
         status = \"shipped\"\nbackend = {{ sunbird-plugin = {{ name = \"stream-plus\" }} }}\n"
    );
    build_index(vec![parse(&toml).unwrap_or_else(|err| panic!("{err}"))]).unwrap()
}

#[test]
fn paid_tweak_users_are_marked_paid() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("stream-plus/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("lib.rs"),
        "sunbird_sdk::plugin!(description: \"x\");\nfn f() { Tweak::UnlockStreamQuality; }\n",
    )
    .unwrap();
    let err = cross_check(&paid_index(false), dir.path()).unwrap_err();
    assert!(err.to_string().contains("StreamPlus"), "{err}");
    cross_check(&paid_index(true), dir.path()).unwrap_or_else(|err| panic!("{err}"));
}

#[test]
fn missing_plugins_fail_unless_planned() {
    let dir = tempfile::tempdir().unwrap();
    let err = cross_check(&paid_index(false), dir.path()).unwrap_err();
    assert!(err.to_string().contains("stream-plus"), "{err}");
    let mut planned = paid_index(false);
    planned.modules[0].toggles[0].status = Status::Planned;
    cross_check(&planned, dir.path()).unwrap_or_else(|err| panic!("{err}"));
}

#[test]
fn dist_refuses_without_pinned_keys() {
    let out = tempfile::tempdir().unwrap();
    let marker = out.path().join("files/keep.txt");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, b"untouched").unwrap();
    let args = DistArgs {
        channel: Channel::Alpha,
        version: Version::parse("0.1.0-alpha.1").unwrap(),
        serial: 1,
        downgrade_from: Vec::new(),
        add_key: Vec::new(),
        revoke_key: Vec::new(),
        out: Some(out.path().to_path_buf()),
    };
    let err = dist(&args, &TrustStore::default()).unwrap_err();
    assert!(matches!(err, XtaskError::Unpinned), "{err}");
    assert!(err.to_string().contains("xtask keygen"));
    assert_eq!(std::fs::read(&marker).unwrap(), b"untouched");
}
