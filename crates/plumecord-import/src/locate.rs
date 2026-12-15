use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::read::plain_file;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Kind {
    Vencord,
    Equicord,
    Vesktop,
    Equibop,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Vencord, Self::Equicord, Self::Vesktop, Self::Equibop];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Vencord => "Vencord",
            Self::Equicord => "Equicord",
            Self::Vesktop => "Vesktop",
            Self::Equibop => "Equibop",
        }
    }

    #[must_use]
    pub const fn folder(self) -> &'static str {
        match self {
            Self::Vencord => "Vencord",
            Self::Equicord => "Equicord",
            Self::Vesktop => "vesktop",
            Self::Equibop => "equibop",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub kind: Kind,
    pub settings: PathBuf,
    pub themes: PathBuf,
}

impl Install {
    fn at(kind: Kind, root: &Path) -> Self {
        let base = root.join(kind.folder());
        Self {
            kind,
            settings: base.join("settings").join("settings.json"),
            themes: base.join("themes"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Roots(pub Vec<PathBuf>);

impl Roots {
    #[must_use]
    pub fn from_env() -> Self {
        let home = || absolute(env::var_os("HOME").map(PathBuf::from));
        let root = if cfg!(windows) {
            absolute(env::var_os("APPDATA").map(PathBuf::from))
        } else if cfg!(target_os = "macos") {
            home().map(|home| home.join("Library").join("Application Support"))
        } else {
            absolute(env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
                .or_else(|| home().map(|home| home.join(".config")))
        };
        Self(root.into_iter().collect())
    }
}

fn absolute(path: Option<PathBuf>) -> Option<PathBuf> {
    path.filter(|path| path.is_absolute())
}

#[must_use]
pub fn find(roots: &Roots) -> Vec<Install> {
    Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            roots
                .0
                .iter()
                .map(|root| Install::at(kind, root))
                .find(|install| {
                    fs::symlink_metadata(&install.settings).is_ok_and(|meta| plain_file(&meta))
                })
        })
        .collect()
}
