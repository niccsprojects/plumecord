use std::collections::BTreeMap;
use std::io;

use crate::decide::verify_file;
use crate::manifest::{FileEntry, SafePath, asset_name};
use crate::setup::{find, pack};

pub const APP_PACK: &str = "update-app.pack";
pub const FEATURES_PACK: &str = "update-features.pack";
pub const PACKS: [&str; 2] = [APP_PACK, FEATURES_PACK];
const ROOM: u64 = 1 << 20;

#[must_use]
pub fn published_name(name: &str) -> &str {
    match name {
        "manifest.json" => "update.json",
        "manifest.json.minisig" => "update.json.minisig",
        name => name,
    }
}

#[must_use]
pub fn pack_of(path: &SafePath) -> &'static str {
    match path.as_str() {
        "plumecord.dll" | "plumecord.exe" => APP_PACK,
        _ => FEATURES_PACK,
    }
}

#[must_use]
pub fn pack_files(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    pack(b"", files)
}

#[must_use]
pub fn unpack_files(packed: &[u8], wanted: &[&FileEntry]) -> BTreeMap<String, Vec<u8>> {
    let mut sizes: BTreeMap<String, u64> = wanted
        .iter()
        .map(|entry| (asset_name(&entry.path), entry.size))
        .collect();
    let mut files = find(packed, &mut |name| sizes.remove(name));
    for entry in wanted {
        let name = asset_name(&entry.path);
        if files
            .get(&name)
            .is_some_and(|bytes| verify_file(entry, bytes).is_err())
        {
            files.remove(&name);
        }
    }
    files
}

pub fn fetch_files(
    changed: &[FileEntry],
    listed: &[FileEntry],
    fetch: &mut dyn FnMut(&str, u64) -> io::Result<Vec<u8>>,
) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for pack in PACKS {
        let wanted: Vec<&FileEntry> = changed
            .iter()
            .filter(|entry| pack_of(&entry.path) == pack)
            .collect();
        if wanted.is_empty() {
            continue;
        }
        let limit = listed
            .iter()
            .filter(|entry| pack_of(&entry.path) == pack)
            .fold(ROOM, |limit, entry| limit.saturating_add(entry.size));
        let packed = fetch(pack, limit);
        if let Ok(packed) = &packed {
            files.extend(unpack_files(packed, &wanted));
        }
        for entry in wanted {
            let name = asset_name(&entry.path);
            if files.contains_key(&name) {
                continue;
            }
            let loose = fetch(&name, entry.size).map_err(|err| match &packed {
                Ok(_) => io::Error::other(format!("{pack} holds no whole {name}, and {err}")),
                Err(first) => io::Error::new(first.kind(), format!("{pack}: {first}")),
            })?;
            files.insert(name, loose);
        }
    }
    Ok(files)
}
