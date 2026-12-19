use std::fmt;

use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{UpdateError, malformed};
use crate::manifest::{KeyChanges, Manifest, hex, is_lower_hex};
use crate::pinned;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeyId(String);

impl KeyId {
    #[must_use]
    pub fn of(public_key: &str) -> Self {
        Self(hex(&Sha256::digest(public_key.trim().as_bytes())[..8]))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for KeyId {
    type Error = UpdateError;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        if is_lower_hex(&id, 16) {
            Ok(Self(id))
        } else {
            Err(malformed(format_args!("invalid key id {id:?}")))
        }
    }
}

impl From<KeyId> for String {
    fn from(id: KeyId) -> Self {
        id.0
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedKey {
    id: KeyId,
    public_key: String,
    number: [u8; 8],
    key: PublicKey,
}

impl TrustedKey {
    pub fn new(public_key: &str) -> Result<Self, UpdateError> {
        let public_key = public_key.trim();
        let key = PublicKey::from_base64(public_key).map_err(malformed)?;
        let header = header(public_key)
            .filter(|header| header.starts_with(b"Ed"))
            .ok_or_else(|| malformed(format_args!("not an ed25519 public key {public_key:?}")))?;
        Ok(Self {
            id: KeyId::of(public_key),
            public_key: public_key.to_owned(),
            number: key_number(&header),
            key,
        })
    }

    #[must_use]
    pub const fn id(&self) -> &KeyId {
        &self.id
    }

    #[must_use]
    pub fn public_key(&self) -> &str {
        &self.public_key
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct TrustStore {
    keys: Vec<TrustedKey>,
}

impl TrustStore {
    #[must_use]
    pub fn pinned() -> Self {
        Self::from_pins(pinned::PRIMARY, pinned::BACKUP, pinned::CI)
            .expect("pinned keys are valid minisign public keys")
    }

    pub fn from_pins(primary: &str, backup: &str, ci: &str) -> Result<Self, UpdateError> {
        if primary == pinned::UNSET || backup == pinned::UNSET {
            return Ok(Self::default());
        }
        Self::from_public_keys(
            [primary, backup, ci]
                .into_iter()
                .filter(|key| *key != pinned::UNSET),
        )
    }

    pub fn from_public_keys<I, S>(public_keys: I) -> Result<Self, UpdateError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut store = Self::default();
        for public_key in public_keys {
            store.insert(TrustedKey::new(public_key.as_ref())?);
        }
        Ok(store)
    }

    #[must_use]
    pub fn keys(&self) -> &[TrustedKey] {
        &self.keys
    }

    pub(crate) fn contains(&self, id: &KeyId) -> bool {
        self.keys.iter().any(|key| &key.id == id)
    }

    fn insert(&mut self, key: TrustedKey) {
        if !self.contains(&key.id) {
            self.keys.push(key);
        }
    }

    pub(crate) fn with_changes(&self, changes: &KeyChanges) -> Result<Self, UpdateError> {
        let mut next = self.clone();
        for public_key in &changes.add {
            next.insert(TrustedKey::new(public_key)?);
        }
        next.keys.retain(|key| !changes.revoke.contains(&key.id));
        if next.keys.is_empty() {
            return Err(UpdateError::LastKeyRevoked);
        }
        Ok(next)
    }
}

impl TryFrom<Vec<String>> for TrustStore {
    type Error = UpdateError;

    fn try_from(public_keys: Vec<String>) -> Result<Self, Self::Error> {
        Self::from_public_keys(public_keys)
    }
}

impl From<TrustStore> for Vec<String> {
    fn from(store: TrustStore) -> Self {
        store.keys.into_iter().map(|key| key.public_key).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    manifest: Manifest,
    signer: KeyId,
}

impl Verified {
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    #[must_use]
    pub const fn signer(&self) -> &KeyId {
        &self.signer
    }
}

pub fn verify_manifest(
    manifest_json: &[u8],
    minisig: &str,
    trust: &TrustStore,
) -> Result<Verified, UpdateError> {
    let signature = Signature::decode(minisig).map_err(|_| UpdateError::BadSignature)?;
    let number = minisig
        .lines()
        .nth(1)
        .and_then(header)
        .map(|header| key_number(&header))
        .ok_or(UpdateError::BadSignature)?;
    let mut candidates = trust
        .keys
        .iter()
        .filter(|key| key.number == number)
        .peekable();
    if candidates.peek().is_none() {
        return Err(UpdateError::UntrustedKey);
    }
    let signer = candidates
        .find(|key| key.key.verify(manifest_json, &signature, false).is_ok())
        .ok_or(UpdateError::BadSignature)?;
    Ok(Verified {
        manifest: Manifest::parse(manifest_json)?,
        signer: signer.id.clone(),
    })
}

fn header(base64: &str) -> Option<[u8; 12]> {
    let mut bytes = [0u8; 12];
    let prefix = base64.as_bytes().get(..16)?;
    for (chunk, out) in prefix.chunks(4).zip(bytes.chunks_mut(3)) {
        let mut word = 0u32;
        for &c in chunk {
            word = word << 6 | sextet(c)?;
        }
        out.copy_from_slice(&word.to_be_bytes()[1..]);
    }
    Some(bytes)
}

fn key_number(header: &[u8; 12]) -> [u8; 8] {
    let mut number = [0u8; 8];
    number.copy_from_slice(&header[2..10]);
    number
}

const fn sextet(c: u8) -> Option<u32> {
    let value = match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    };
    Some(value as u32)
}
