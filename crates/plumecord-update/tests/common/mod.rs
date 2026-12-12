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

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_decode(text: &str) -> Vec<u8> {
    let (mut out, mut word, mut bits) = (Vec::new(), 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let value = ALPHABET.iter().position(|&a| a == c).unwrap();
        word = word << 6 | u32::try_from(value).unwrap();
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((word >> bits) & 0xff).unwrap());
        }
    }
    out
}

fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                let index = usize::try_from((n >> (18 - 6 * i)) & 63).unwrap();
                out.push(char::from(ALPHABET[index]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn patch(base64: &str, at: usize, replacement: &[u8]) -> String {
    let mut bytes = b64_decode(base64);
    bytes[at..at + replacement.len()].copy_from_slice(replacement);
    b64_encode(&bytes)
}

pub fn key_number(base64: &str) -> [u8; 8] {
    b64_decode(base64)[2..10].try_into().unwrap()
}

pub fn patch_signature_number(minisig: &str, number: [u8; 8]) -> String {
    let mut lines: Vec<String> = minisig.lines().map(str::to_owned).collect();
    lines[1] = patch(&lines[1], 2, &number);
    lines.join("\n") + "\n"
}
