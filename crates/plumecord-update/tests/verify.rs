mod common;

use std::sync::LazyLock;

use common::{Signer, bytes, manifest, signed, store};
use plumecord_update::{FileEntry, TrustStore, UpdateError, verify_file, verify_manifest};
use proptest::prelude::*;
use serde_json::json;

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
fn empty_store_trusts_nothing() {
    let primary = Signer::new();
    let result = signed(&manifest(), &primary, &TrustStore::default());
    assert!(matches!(result, Err(UpdateError::UntrustedKey)));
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
