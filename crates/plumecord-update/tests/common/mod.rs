#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Cursor;

use minisign::{KeyAlgorithm, KeyPair};
use plumecord_update::{
    Channel, InstallState, KeyId, Sha256Hex, TrustStore, UpdateError, Verified, verify_manifest,
};
use serde_json::{Value, json};

pub struct Signer {
    keypair: KeyPair,
    pub public: String,
}

impl Signer {
    pub fn new() -> Self {
        let keypair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let public = keypair.pk.to_base64();
        Self { keypair, public }
    }

    pub fn id(&self) -> KeyId {
        KeyId::of(&self.public)
    }

    pub fn sign(&self, bytes: &[u8]) -> String {
        minisign::sign(
            None,
            &self.keypair.sk,
            Cursor::new(bytes),
            Some("plumecord"),
            None,
        )
        .unwrap()
        .into_string()
    }
}

pub fn store(signers: &[&Signer]) -> TrustStore {
    TrustStore::from_public_keys(signers.iter().map(|s| s.public.as_str())).unwrap()
}

pub fn hash(content: &str) -> String {
    Sha256Hex::of(content.as_bytes()).to_string()
}

pub fn manifest() -> Value {
    json!({
        "schema": 1,
        "channel": "alpha",
        "serial": 8,
        "version": "0.3.0",
        "files": [
            { "path": "bin/plumecord.dll", "sha256": hash("dll"), "size": 3 },
            { "path": "mods/core.wasm", "sha256": hash("core"), "size": 4 },
            { "path": "mods/theme.css", "sha256": hash("css"), "size": 3 },
        ],
        "downgrade_allowed_from": [],
        "keys": { "add": [], "revoke": [] },
    })
}

pub fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

pub fn signed(value: &Value, signer: &Signer, trust: &TrustStore) -> Result<Verified, UpdateError> {
    let json = bytes(value);
    verify_manifest(&json, &signer.sign(&json), trust)
}

pub fn state(serial: u64, version: &str, channel: Channel, trust: TrustStore) -> InstallState {
    let files = [
        ("bin/plumecord.dll", "dll"),
        ("mods/core.wasm", "core"),
        ("mods/theme.css", "css"),
    ]
    .into_iter()
    .map(|(path, content)| (path.parse().unwrap(), Sha256Hex::of(content.as_bytes())))
    .collect::<BTreeMap<_, _>>();
    InstallState {
        serial,
        version: version.parse().unwrap(),
        channel,
        trust,
        files,
    }
}
