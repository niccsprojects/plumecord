use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub sha256: String,
    pub grants: BTreeSet<String>,
    pub origin: String,
    #[serde(default)]
    pub replaces_bundled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ledger(BTreeMap<String, Approval>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub grants: BTreeSet<String>,
    pub origin: &'a str,
    pub bundled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Install {
        grants: BTreeSet<String>,
    },
    Update {
        added: BTreeSet<String>,
        kept: BTreeSet<String>,
    },
    Unchanged,
    ReplaceBundled {
        grants: BTreeSet<String>,
    },
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

impl Ledger {
    #[must_use]
    pub fn load(path: &Path) -> Self {
        Self::open(path).unwrap_or_default()
    }

    pub fn open(path: &Path) -> std::io::Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = Path::new(&tmp);
        std::fs::File::create(tmp)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            })
            .and_then(|()| std::fs::rename(tmp, path))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(tmp);
            })
    }

    #[must_use]
    pub fn allows(&self, name: &str, bytes: &[u8]) -> bool {
        self.0
            .get(name)
            .is_some_and(|approval| approval.sha256 == sha256(bytes))
    }

    #[must_use]
    pub fn replaces_bundled(&self, name: &str, bytes: &[u8]) -> bool {
        self.0
            .get(name)
            .is_some_and(|approval| approval.replaces_bundled && approval.sha256 == sha256(bytes))
    }

    pub fn approve(&mut self, candidate: &Candidate<'_>) {
        self.0.insert(
            candidate.name.to_owned(),
            Approval {
                sha256: sha256(candidate.bytes),
                grants: candidate.grants.clone(),
                origin: candidate.origin.to_owned(),
                replaces_bundled: candidate.bundled,
            },
        );
    }

    pub fn forget(&mut self, name: &str) {
        self.0.remove(name);
    }
}

#[must_use]
pub fn ask(ledger: &Ledger, candidate: &Candidate<'_>) -> Ask {
    let approved = ledger
        .0
        .get(candidate.name)
        .filter(|approval| approval.replaces_bundled || !candidate.bundled);
    match approved {
        Some(approval) if approval.sha256 == sha256(candidate.bytes) => Ask::Unchanged,
        Some(approval) => Ask::Update {
            added: candidate
                .grants
                .difference(&approval.grants)
                .cloned()
                .collect(),
            kept: candidate
                .grants
                .intersection(&approval.grants)
                .cloned()
                .collect(),
        },
        None if candidate.bundled => Ask::ReplaceBundled {
            grants: candidate.grants.clone(),
        },
        None => Ask::Install {
            grants: candidate.grants.clone(),
        },
    }
}

#[must_use]
pub fn describe(grant: &str) -> &'static str {
    match grant {
        "gateway" => {
            "Sees every event Discord sends you, including messages in every chat you can read"
        }
        "rewrite" => "Can change or hide events before Discord shows them",
        "gateway-send" => {
            "Can change or block what Discord sends for you, like your status and voice state"
        }
        "discord-read" => "Can read from Discord as you, and sees the requests Discord makes",
        "discord-write" => "Can act as you on Discord, like sending messages or changing settings",
        "http" => "Can contact any website and load images and links from anywhere",
        "messages" => "Can read and rewrite messages and what you type",
        "hooks" => "Reaches inside Discord itself, which opens up everything except native code",
        "native" => "Runs its own native code on your computer with nothing holding it back",
        _ => "Unknown permission, treat it as full access",
    }
}
