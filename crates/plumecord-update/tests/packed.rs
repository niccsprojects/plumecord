use std::collections::BTreeMap;
use std::io;

use plumecord_update::{
    APP_PACK, FEATURES_PACK, FileEntry, Sha256Hex, asset_name, fetch_files, pack_files, pack_of,
    setup, unpack_files,
};

type Files = BTreeMap<String, Vec<u8>>;

const LISTED: [(&str, &[u8]); 4] = [
    ("plumecord.dll", b"MZ loader"),
    ("plumecord.exe", b"MZ launcher"),
    ("plugins/a.wasm", b"a a a a a a a a a a a a a a a"),
    ("plugins/empty.wasm", b""),
];

fn entry(path: &str, bytes: &[u8]) -> FileEntry {
    FileEntry {
        path: path.parse().unwrap(),
        sha256: Sha256Hex::of(bytes),
        size: bytes.len() as u64,
    }
}

fn listed() -> Vec<FileEntry> {
    LISTED
        .iter()
        .map(|(path, bytes)| entry(path, bytes))
        .collect()
}

fn whole() -> Files {
    listed()
        .iter()
        .zip(LISTED)
        .map(|(entry, (_, bytes))| (asset_name(&entry.path), bytes.to_vec()))
        .collect()
}

fn published() -> Files {
    let mut packs: BTreeMap<&str, Files> = BTreeMap::new();
    for entry in listed() {
        let name = asset_name(&entry.path);
        let bytes = whole()[&name].clone();
        packs
            .entry(pack_of(&entry.path))
            .or_default()
            .insert(name, bytes);
    }
    packs
        .into_iter()
        .map(|(name, files)| (name.to_owned(), pack_files(&files)))
        .collect()
}

fn served(changed: &[FileEntry], assets: &Files) -> (io::Result<Files>, Vec<String>) {
    let mut asked = Vec::new();
    let files = fetch_files(changed, &listed(), &mut |name, limit| {
        asked.push(name.to_owned());
        let bytes = assets.get(name).ok_or(io::ErrorKind::NotFound)?;
        if bytes.len() as u64 > limit {
            return Err(io::Error::other("larger than the limit"));
        }
        Ok(bytes.clone())
    });
    (files, asked)
}

#[test]
fn an_update_takes_each_pack_it_needs_once() {
    let (files, asked) = served(&listed(), &published());
    assert_eq!(files.unwrap(), whole());
    assert_eq!(asked, [APP_PACK, FEATURES_PACK]);
    let (files, asked) = served(&listed()[2..3], &published());
    assert_eq!(files.unwrap().len(), 1);
    assert_eq!(asked, [FEATURES_PACK]);
    let (files, asked) = served(&[], &published());
    assert!(files.unwrap().is_empty() && asked.is_empty());
}

#[test]
fn a_release_with_loose_files_still_works() {
    let (files, asked) = served(&listed(), &whole());
    assert_eq!(files.unwrap(), whole());
    assert_eq!(asked.len(), 6);
}

#[test]
fn a_cut_swapped_or_oversized_pack_gives_nothing() {
    let good = published();
    let pack = &good[APP_PACK];
    let swapped = Files::from([
        ("plumecord.dll".to_owned(), b"MZ forged".to_vec()),
        ("plumecord.exe".to_owned(), b"MZ launcher".to_vec()),
    ]);
    let cut = [&pack[..pack.len() / 2], &pack[pack.len() - 16..]].concat();
    let large = vec![0; 2 << 20];
    for (what, bad) in [
        ("cut at the end", &pack[..pack.len() - 1]),
        ("cut in the middle", &cut[..]),
        ("swapped", &pack_files(&swapped)[..]),
        ("the other pack", &good[FEATURES_PACK][..]),
        ("too large", &large[..]),
        ("junk", &b"junk"[..]),
        ("empty", &b""[..]),
    ] {
        let mut assets = good.clone();
        assets.insert(APP_PACK.to_owned(), bad.to_vec());
        assert!(served(&listed(), &assets).0.is_err(), "{what}");
    }
}

#[test]
fn only_listed_names_leave_a_pack_and_only_as_listed() {
    let all = listed();
    let wanted: Vec<&FileEntry> = all.iter().collect();
    let mut more = whole();
    for foreign in ["..\\evil.exe", "../evil.exe", "C:/evil.exe", "state.json"] {
        more.insert(foreign.to_owned(), b"MZ evil".to_vec());
    }
    assert_eq!(unpack_files(&pack_files(&more), &wanted), whole());

    let mut longer = whole();
    longer.insert("plumecord.dll".to_owned(), vec![0; 5 << 20]);
    let mut rest = whole();
    rest.remove("plumecord.dll");
    assert_eq!(unpack_files(&pack_files(&longer), &wanted), rest);
}

#[test]
fn a_name_that_comes_twice_counts_once() {
    let one =
        |bytes: &[u8]| pack_files(&Files::from([("plumecord.dll".to_owned(), bytes.to_vec())]));
    let (first, second) = (one(b"MZ forged"), one(b"MZ loader"));
    let twice = [&first[..first.len() - 16], &second[..]].concat();
    let dll = entry("plumecord.dll", b"MZ loader");
    assert!(unpack_files(&twice, &[&dll]).is_empty());
    assert_eq!(unpack_files(&second, &[&dll]).len(), 1);
}

#[test]
fn a_wrong_length_in_a_pack_is_refused_before_unpacking() {
    let files = Files::from([("plumecord.dll".to_owned(), b"MZ loader".to_vec())]);
    let mut pack = pack_files(&files);
    assert_eq!(setup::unpack(&pack), Some(files));
    let len = 8 + "plumecord.dll".len() + 1;
    let dll = entry("plumecord.dll", b"MZ loader");
    for wrong in [0, 8, 10, u64::MAX] {
        pack[len..len + 8].copy_from_slice(&wrong.to_le_bytes());
        assert!(unpack_files(&pack, &[&dll]).is_empty(), "{wrong}");
    }
}
