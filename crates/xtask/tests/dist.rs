use std::path::Path;

use plumecord_update::{Channel, TrustStore};
use semver::Version;
use xtask::dist::{dist, plugin_allowlist};
use xtask::{DistArgs, XtaskError};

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
