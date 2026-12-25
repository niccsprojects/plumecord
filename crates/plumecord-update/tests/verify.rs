mod common;

use std::sync::LazyLock;

use common::{Signer, bytes, key_number, manifest, patch, patch_signature_number, signed, store};
use plumecord_update::pinned::{CI, UNSET};
use plumecord_update::{FileEntry, TrustStore, UpdateError, verify_file, verify_manifest};
use proptest::prelude::*;
use serde_json::json;

const LEGACY_PUBLIC: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const LEGACY_SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==";

#[test]
fn rejects_unknown_field() {
    let primary = Signer::new();
    let mut value = manifest();
    value["extra"] = json!(true);
    let result = signed(&value, &primary, &store(&[&primary]));
    assert!(matches!(result, Err(UpdateError::Malformed(_))));
}

#[test]
fn rejects_schema_2() {
    let primary = Signer::new();
    let mut value = manifest();
    value["schema"] = json!(2);
    value["delta_from"] = json!("0.2.0");
    let result = signed(&value, &primary, &store(&[&primary]));
    assert!(matches!(result, Err(UpdateError::SchemaUnsupported(2))));
}

#[test]
fn rejects_unsafe_paths() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    for path in [
        "../a",
        "/a",
        "C:/a",
        "a\\b",
        "a/./b",
        "a//b",
        "",
        "a:b",
        "a/b.",
        "a./b",
        "a/b ",
        "a /b",
        "a\u{0}b",
        "a\u{1f}b",
        "a\tb",
        "a\u{7f}b",
        "con",
        "CON",
        "a/Prn",
        "aux.txt",
        "mods/nul.tar.gz",
        "con .txt",
        "COM1",
        "com9.log",
        "lpt1",
        "LPT9.dll",
        "COM\u{b9}",
        "com\u{b2}.txt",
        "lpt\u{b3}",
    ] {
        let mut value = manifest();
        value["files"][0]["path"] = json!(path);
        let result = signed(&value, &primary, &trust);
        assert!(matches!(result, Err(UpdateError::Malformed(_))), "{path:?}");
    }
}

#[test]
fn accepts_device_lookalike_paths() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    for path in [
        "console.log",
        "com10",
        "lptx.txt",
        "mods/nullable.wasm",
        ".config/a",
        "a.b/c",
    ] {
        let mut value = manifest();
        value["files"][0]["path"] = json!(path);
        assert!(signed(&value, &primary, &trust).is_ok(), "{path:?}");
    }
}

#[test]
fn rejects_case_duplicate_paths() {
    let primary = Signer::new();
    let mut value = manifest();
    value["files"][1]["path"] = json!("BIN/Plumecord.DLL");
    let result = signed(&value, &primary, &store(&[&primary]));
    assert!(matches!(result, Err(UpdateError::Malformed(_))));
}

#[test]
fn shared_key_number_selects_the_verifying_key() {
    let (first, second) = (Signer::new(), Signer::new());
    let number = key_number(&first.public);
    let clash = patch(&second.public, 2, &number);
    let trust = TrustStore::from_public_keys([clash.as_str(), first.public.as_str()]).unwrap();
    assert_eq!(trust.keys().len(), 2);
    let json = bytes(&manifest());

    let by_first = verify_manifest(&json, &first.sign(&json), &trust).unwrap();
    assert_eq!(by_first.signer(), &first.id());

    let renumbered = patch_signature_number(&second.sign(&json), number);
    let by_second = verify_manifest(&json, &renumbered, &trust).unwrap();
    assert_eq!(by_second.signer(), trust.keys()[0].id());
    assert_ne!(by_second.signer(), &first.id());

    let mut tampered = json.clone();
    tampered[0] ^= 0x01;
    let result = verify_manifest(&tampered, &first.sign(&json), &trust);
    assert!(matches!(result, Err(UpdateError::BadSignature)));
    let result = verify_manifest(&json, &second.sign(&json), &trust);
    assert!(matches!(result, Err(UpdateError::UntrustedKey)));
}

#[test]
fn rejects_overlong_path() {
    let primary = Signer::new();
    let trust = store(&[&primary]);
    let mut value = manifest();
    value["files"][0]["path"] = json!("a".repeat(255));
    assert!(signed(&value, &primary, &trust).is_ok());
    value["files"][0]["path"] = json!("a".repeat(256));
    let result = signed(&value, &primary, &trust);
    assert!(matches!(result, Err(UpdateError::Malformed(_))));
}

#[test]
fn rejects_non_lowercase_hash() {
    let primary = Signer::new();
    let mut value = manifest();
    let upper = value["files"][0]["sha256"].as_str().unwrap().to_uppercase();
    value["files"][0]["sha256"] = json!(upper);
    let result = signed(&value, &primary, &store(&[&primary]));
    assert!(matches!(result, Err(UpdateError::Malformed(_))));
}

#[test]
fn signature_is_checked_before_parsing() {
    let (primary, stranger) = (Signer::new(), Signer::new());
    let trust = store(&[&primary]);
    let garbage = b"{not json";
    let by_stranger = verify_manifest(garbage, &stranger.sign(garbage), &trust);
    assert!(matches!(by_stranger, Err(UpdateError::UntrustedKey)));
    let by_primary = verify_manifest(garbage, &primary.sign(garbage), &trust);
    assert!(matches!(by_primary, Err(UpdateError::Malformed(_))));
}

#[test]
fn rejects_malformed_signature() {
    let primary = Signer::new();
    let json = bytes(&manifest());
    let trust = store(&[&primary]);
    for signature in ["", "untrusted comment: x\nnot base64\n", "garbage"] {
        let result = verify_manifest(&json, signature, &trust);
        assert!(
            matches!(result, Err(UpdateError::BadSignature)),
            "{signature:?}"
        );
    }
}

#[test]
fn rejects_legacy_signature() {
    let trust = TrustStore::from_public_keys([LEGACY_PUBLIC]).unwrap();
    let result = verify_manifest(b"test", LEGACY_SIGNATURE, &trust);
    assert!(matches!(result, Err(UpdateError::BadSignature)));
}

#[test]
fn empty_store_trusts_nothing() {
    let primary = Signer::new();
    let result = signed(&manifest(), &primary, &TrustStore::default());
    assert!(matches!(result, Err(UpdateError::UntrustedKey)));
}

#[test]
fn pinned_store_holds_every_pinned_key_once() {
    let keys = 2 + usize::from(CI != UNSET);
    assert_eq!(TrustStore::pinned().keys().len(), keys);
}

#[test]
fn trust_store_serde_round_trip() {
    let (primary, backup) = (Signer::new(), Signer::new());
    let trust = store(&[&primary, &backup, &primary]);
    assert_eq!(trust.keys().len(), 2);
    let json = serde_json::to_string(&trust).unwrap();
    assert_eq!(
        json,
        serde_json::to_string(&[&primary.public, &backup.public]).unwrap()
    );
    let back: TrustStore = serde_json::from_str(&json).unwrap();
    assert_eq!(back, trust);
    let bad = serde_json::from_str::<TrustStore>(r#"["RWnotakey"]"#);
    assert!(bad.is_err());
}

fn entry(content: &str, size: u64) -> FileEntry {
    serde_json::from_value(json!({
        "path": "mods/core.wasm",
        "sha256": common::hash(content),
        "size": size,
    }))
    .unwrap()
}

#[test]
fn verify_file_hash_mismatch() {
    let result = verify_file(&entry("core", 4), b"cord");
    assert!(
        matches!(result, Err(UpdateError::HashMismatch { path }) if path.as_str() == "mods/core.wasm")
    );
}

#[test]
fn verify_file_size_mismatch() {
    let result = verify_file(&entry("core", 4), b"cores");
    assert!(matches!(
        result,
        Err(UpdateError::SizeMismatch {
            expected: 4,
            got: 5,
            ..
        })
    ));
}

static FIXTURE: LazyLock<(Vec<u8>, String, TrustStore)> = LazyLock::new(|| {
    let primary = Signer::new();
    let json = bytes(&manifest());
    let signature = primary.sign(&json);
    (json, signature, store(&[&primary]))
});

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn any_single_byte_mutation_fails(index in any::<prop::sample::Index>(), flip in 1u8..=255) {
        let (json, signature, trust) = &*FIXTURE;
        let mut mutated = json.clone();
        let at = index.index(mutated.len());
        mutated[at] ^= flip;
        let result = verify_manifest(&mutated, signature, trust);
        prop_assert!(matches!(result, Err(UpdateError::BadSignature)));
    }
}
