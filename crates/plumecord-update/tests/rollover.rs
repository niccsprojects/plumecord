mod common;

use common::{Signer, bytes, manifest, patch, signed, state, store};
use plumecord_update::pinned::UNSET;
use plumecord_update::{
    Channel, KeyId, TrustStore, UpdateError, apply_key_changes, trust_own_release,
};
use serde_json::json;

#[test]
fn rollover_add_then_new_key_accepted() {
    let (primary, backup, next) = (Signer::new(), Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary, &backup]));
    assert!(matches!(
        signed(&manifest(), &next, &installed.trust),
        Err(UpdateError::UntrustedKey)
    ));

    let mut value = manifest();
    value["keys"]["add"] = json!([next.public]);
    let verified = signed(&value, &primary, &installed.trust).unwrap();
    apply_key_changes(&verified, &mut installed).unwrap();

    let accepted = signed(&manifest(), &next, &installed.trust).unwrap();
    assert_eq!(accepted.signer(), &next.id());
    assert_eq!(installed.trust.keys().len(), 3);
    assert_eq!(installed.serial, 7);
}

#[test]
fn revoke_primary_via_backup_then_primary_rejected() {
    let (primary, backup) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary, &backup]));

    let mut value = manifest();
    value["keys"]["revoke"] = json!([primary.id()]);
    let verified = signed(&value, &backup, &installed.trust).unwrap();
    apply_key_changes(&verified, &mut installed).unwrap();

    assert!(matches!(
        signed(&manifest(), &primary, &installed.trust),
        Err(UpdateError::UntrustedKey)
    ));
    assert!(signed(&manifest(), &backup, &installed.trust).is_ok());
}

#[test]
fn revoking_last_key_fails() {
    let primary = Signer::new();
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary]));
    let before = installed.clone();

    let mut value = manifest();
    value["keys"]["revoke"] = json!([primary.id()]);
    let verified = signed(&value, &primary, &installed.trust).unwrap();
    let result = apply_key_changes(&verified, &mut installed);

    assert!(matches!(result, Err(UpdateError::LastKeyRevoked)));
    assert_eq!(installed, before);
}

#[test]
fn revoking_signer_allowed_when_another_key_remains() {
    let (primary, backup) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary, &backup]));
    let mut value = manifest();
    value["keys"]["revoke"] = json!([primary.id()]);
    let verified = signed(&value, &primary, &installed.trust).unwrap();
    apply_key_changes(&verified, &mut installed).unwrap();
    assert_eq!(installed.trust.keys().len(), 1);
    assert_eq!(installed.trust.keys()[0].id(), &backup.id());
}

#[test]
fn key_changes_are_all_or_nothing() {
    let (primary, backup, next) = (Signer::new(), Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary, &backup]));
    let before = installed.clone();
    let mut value = manifest();
    value["keys"] = json!({ "add": [next.public, "RWnotakey"], "revoke": [backup.id()] });
    let verified = signed(&value, &primary, &installed.trust).unwrap();
    let result = apply_key_changes(&verified, &mut installed);
    assert!(matches!(result, Err(UpdateError::Malformed(_))));
    assert_eq!(installed, before);
}

#[test]
fn revocation_wins_over_addition() {
    let (primary, next) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary]));
    let mut value = manifest();
    value["keys"] = json!({ "add": [next.public], "revoke": [next.id()] });
    let verified = signed(&value, &primary, &installed.trust).unwrap();
    apply_key_changes(&verified, &mut installed).unwrap();
    assert_eq!(installed.trust.keys().len(), 1);
}

#[test]
fn untrusted_signer_cannot_change_keys() {
    let (primary, stranger) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary]));
    let before = installed.clone();
    let mut value = manifest();
    value["keys"]["add"] = json!([stranger.public]);
    let verified = signed(&value, &stranger, &store(&[&stranger])).unwrap();
    let result = apply_key_changes(&verified, &mut installed);
    assert!(matches!(result, Err(UpdateError::UntrustedKey)));
    assert_eq!(installed, before);
}

#[test]
fn replayed_manifest_cannot_readd_revoked_key() {
    let (primary, next) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary]));

    let mut add = manifest();
    add["keys"]["add"] = json!([next.public]);
    let add = signed(&add, &primary, &installed.trust).unwrap();
    apply_key_changes(&add, &mut installed).unwrap();
    installed.serial = 8;

    let mut revoke = manifest();
    revoke["serial"] = json!(9);
    revoke["keys"]["revoke"] = json!([next.id()]);
    let revoke = signed(&revoke, &primary, &installed.trust).unwrap();
    apply_key_changes(&revoke, &mut installed).unwrap();
    installed.serial = 9;

    let before = installed.clone();
    let result = apply_key_changes(&add, &mut installed);
    assert!(matches!(
        result,
        Err(UpdateError::ReplayedSerial { seen: 9, got: 8 })
    ));
    assert_eq!(installed, before);
    assert_eq!(installed.trust.keys().len(), 1);
}

#[test]
fn key_changes_follow_channel_and_downgrade_rules() {
    let (primary, next) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary]));
    let before = installed.clone();

    let mut other = manifest();
    other["channel"] = json!("stable");
    other["keys"]["add"] = json!([next.public]);
    let other = signed(&other, &primary, &installed.trust).unwrap();
    assert!(matches!(
        apply_key_changes(&other, &mut installed),
        Err(UpdateError::ChannelMismatch { .. })
    ));

    let mut older = manifest();
    older["version"] = json!("0.2.0");
    older["keys"]["add"] = json!([next.public]);
    let older = signed(&older, &primary, &installed.trust).unwrap();
    assert!(matches!(
        apply_key_changes(&older, &mut installed),
        Err(UpdateError::Downgrade { .. })
    ));
    assert_eq!(installed, before);
}

#[test]
fn rejects_non_ed25519_keys() {
    let (primary, next) = (Signer::new(), Signer::new());
    let mut installed = state(7, "0.3.0", Channel::Alpha, store(&[&primary]));
    let before = installed.clone();
    for header in [b"SL", b"ED"] {
        let mut value = manifest();
        value["keys"]["add"] = json!([patch(&next.public, 0, header)]);
        let verified = signed(&value, &primary, &installed.trust).unwrap();
        let result = apply_key_changes(&verified, &mut installed);
        assert!(
            matches!(result, Err(UpdateError::Malformed(_))),
            "{header:?}"
        );
    }
    assert_eq!(installed, before);
}

fn trusts(trust: &TrustStore, id: &KeyId) -> bool {
    trust.keys().iter().any(|key| key.id() == id)
}

#[test]
fn pinned_store_takes_the_ci_key_only_when_set() {
    let (primary, backup, ci) = (Signer::new(), Signer::new(), Signer::new());
    let without = TrustStore::from_pins(&primary.public, &backup.public, UNSET).unwrap();
    assert_eq!(without.keys().len(), 2);
    assert!(!trusts(&without, &ci.id()));
    let with = TrustStore::from_pins(&primary.public, &backup.public, &ci.public).unwrap();
    assert_eq!(with.keys().len(), 3);
    assert!(trusts(&with, &ci.id()));
    assert_eq!(
        TrustStore::from_pins(UNSET, &backup.public, &ci.public).unwrap(),
        TrustStore::default()
    );
    assert!(TrustStore::from_pins(&primary.public, &backup.public, "RWnotakey").is_err());
}

#[test]
fn a_pinned_ci_key_is_revoked_on_a_fresh_install_by_the_carried_revocation() {
    let (primary, backup, ci) = (Signer::new(), Signer::new(), Signer::new());
    let fresh = TrustStore::from_pins(&primary.public, &backup.public, &ci.public).unwrap();
    let mut installed = state(0, "0.0.0", Channel::Alpha, fresh);
    let mut value = manifest();
    value["keys"]["revoke"] = json!([ci.id()]);
    let verified = signed(&value, &primary, &installed.trust).unwrap();
    apply_key_changes(&verified, &mut installed).unwrap();
    assert_eq!(installed.trust.keys().len(), 2);
    assert!(!trusts(&installed.trust, &ci.id()));
    let mut again = state(8, "0.3.0", Channel::Alpha, installed.trust.clone());
    let mut value = manifest();
    value["serial"] = json!(9);
    value["keys"]["revoke"] = json!([ci.id()]);
    let verified = signed(&value, &primary, &again.trust).unwrap();
    apply_key_changes(&verified, &mut again).unwrap();
    assert_eq!(again.trust.keys().len(), 2);
}

#[test]
fn a_setup_brings_its_keys_to_an_install_that_missed_them() {
    let (primary, backup, ci, other) = (Signer::new(), Signer::new(), Signer::new(), Signer::new());
    let pinned = TrustStore::from_pins(&primary.public, &backup.public, &ci.public).unwrap();
    let old = state(1, "0.1.0", Channel::Alpha, store(&[&primary, &backup]));
    let mut value = manifest();
    value["serial"] = json!(9);
    value["keys"]["add"] = json!([ci.public]);
    let json = bytes(&value);

    let mut rescued = old.clone();
    trust_own_release(&mut rescued, &json, &ci.sign(&json), &pinned);
    let verified = signed(&value, &ci, &rescued.trust).unwrap();
    apply_key_changes(&verified, &mut rescued).unwrap();
    assert!(trusts(&rescued.trust, &ci.id()));

    for signer in [&primary, &other] {
        let mut same = old.clone();
        trust_own_release(&mut same, &json, &signer.sign(&json), &pinned);
        assert_eq!(same, old);
    }
    let mut same = old.clone();
    trust_own_release(&mut same, b"{}", &ci.sign(&json), &pinned);
    assert_eq!(same, old);
}
