mod common;

use common::{Signer, hash, manifest, signed, state, store};
use plumecord_update::{Channel, Decision, InstallState, UpdateError, decide};
use serde_json::json;

#[test]
fn rejects_replayed_serial() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["serial"] = json!(7);
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust));
    assert!(matches!(
        result,
        Err(UpdateError::ReplayedSerial { seen: 7, got: 7 })
    ));
}

#[test]
fn rejects_downgrade() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["version"] = json!("0.2.0");
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust));
    assert!(matches!(
        result,
        Err(UpdateError::Downgrade { installed, offered })
            if installed.to_string() == "0.3.0" && offered.to_string() == "0.2.0"
    ));
}

#[test]
fn allows_listed_downgrade() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["version"] = json!("0.2.0");
    value["downgrade_allowed_from"] = json!(["0.3.0"]);
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust));
    assert!(matches!(result, Ok(Decision::Update { to, .. }) if to.to_string() == "0.2.0"));
}

#[test]
fn rejects_other_channel() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["channel"] = json!("beta");
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust));
    assert!(matches!(
        result,
        Err(UpdateError::ChannelMismatch {
            expected: Channel::Alpha,
            got: Channel::Beta
        })
    ));
}

#[test]
fn same_version_higher_serial_updates_changed_files() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["files"][1]["sha256"] = json!(hash("core2"));
    value["files"][1]["size"] = json!(5);
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust)).unwrap();
    let Decision::Update { to, changed } = result else {
        panic!("expected update, got {result:?}");
    };
    assert_eq!(to.to_string(), "0.3.0");
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].path.as_str(), "mods/core.wasm");
}

#[test]
fn new_files_are_changed() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["version"] = json!("0.4.0");
    value["files"][2]["path"] = json!("mods/extra.css");
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust)).unwrap();
    let Decision::Update { changed, .. } = result else {
        panic!("expected update, got {result:?}");
    };
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].path.as_str(), "mods/extra.css");
}

#[test]
fn up_to_date_when_nothing_changed() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let verified = signed(&manifest(), &primary, &trust).unwrap();
    let installed = state(7, "0.3.0", Channel::Alpha, trust);
    let before = installed.clone();
    let result = decide(&verified, &installed);
    assert_eq!(result, Ok(Decision::UpToDate));
    assert_eq!(installed, before);
}

#[test]
fn newer_version_without_changes_updates_empty() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["version"] = json!("0.3.1");
    let verified = signed(&value, &primary, &trust).unwrap();
    let result = decide(&verified, &state(7, "0.3.0", Channel::Alpha, trust));
    assert!(matches!(result, Ok(Decision::Update { changed, .. }) if changed.is_empty()));
}

#[test]
fn rejects_signer_missing_from_installed_trust() {
    let (primary, backup) = (Signer::new(), Signer::new());
    let verified = signed(&manifest(), &primary, &store(&[&primary, &backup])).unwrap();
    let result = decide(
        &verified,
        &state(7, "0.3.0", Channel::Alpha, store(&[&backup])),
    );
    assert!(matches!(result, Err(UpdateError::UntrustedKey)));
}

#[test]
fn install_state_serde_round_trip() {
    let (primary, backup) = (Signer::new(), Signer::new());
    let installed = state(7, "0.3.0", Channel::Beta, store(&[&primary, &backup]));
    let json = serde_json::to_value(&installed).unwrap();
    assert_eq!(json["channel"], "beta");
    assert_eq!(json["trust"], json!([primary.public, backup.public]));
    assert_eq!(json["files"]["mods/core.wasm"], json!(hash("core")));
    let back: InstallState = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back, installed);

    let mut unsafe_key = json;
    unsafe_key["files"]["../escape"] = json!(hash("x"));
    assert!(serde_json::from_value::<InstallState>(unsafe_key).is_err());
}
