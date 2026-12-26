mod common;

use common::{Signer, manifest, signed, state, store};
use plumecord_update::{Channel, UpdateError, decide};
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
fn rejects_signer_missing_from_installed_trust() {
    let (primary, backup) = (Signer::new(), Signer::new());
    let verified = signed(&manifest(), &primary, &store(&[&primary, &backup])).unwrap();
    let result = decide(
        &verified,
        &state(7, "0.3.0", Channel::Alpha, store(&[&backup])),
    );
    assert!(matches!(result, Err(UpdateError::UntrustedKey)));
}
