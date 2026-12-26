#[path = "../../../modules/media-viewer/src/files.rs"]
#[expect(dead_code, reason = "the module's scenarios use the rest")]
mod files;

use files::{ENTRIES, Entry, Folder, OPENED_CAP, ZipError, folders, opens, unpacked, zip_entries};
use proptest::prelude::*;

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const LOCATOR64: u32 = 0x0706_4b50;

#[derive(Clone, Debug)]
struct File {
    name: Vec<u8>,
    size: u64,
    compressed: u64,
    flags: u16,
    zip64: bool,
}

fn file(name: &str, size: u64) -> File {
    File {
        name: name.as_bytes().to_vec(),
        size,
        compressed: size / 2,
        flags: 0,
        zip64: false,
    }
}

fn directory(files: &[File]) -> Vec<u8> {
    let mut out = Vec::new();
    for file in files {
        let mut extra = Vec::new();
        if file.zip64 {
            extra.extend([0x55, 0x54, 1, 0, 9]);
            extra.extend([1, 0, 16, 0]);
            extra.extend(file.size.to_le_bytes());
            extra.extend(file.compressed.to_le_bytes());
        }
        let short = |value: u64| {
            if file.zip64 {
                u32::MAX
            } else {
                u32::try_from(value).unwrap()
            }
        };
        out.extend(CENTRAL.to_le_bytes());
        out.extend([20, 0, 20, 0]);
        out.extend(file.flags.to_le_bytes());
        out.extend([0; 10]);
        out.extend(short(file.compressed).to_le_bytes());
        out.extend(short(file.size).to_le_bytes());
        out.extend(u16::try_from(file.name.len()).unwrap().to_le_bytes());
        out.extend(u16::try_from(extra.len()).unwrap().to_le_bytes());
        out.extend([0; 14]);
        out.extend(&file.name);
        out.extend(extra);
    }
    out
}

fn end(count: u16, size: u32, offset: u32, comment: &[u8]) -> Vec<u8> {
    let mut out = END.to_le_bytes().to_vec();
    out.extend([0; 4]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(offset.to_le_bytes());
    out.extend(u16::try_from(comment.len()).unwrap().to_le_bytes());
    out.extend(comment);
    out
}

fn zip(files: &[File]) -> Vec<u8> {
    let mut out = LOCAL.to_le_bytes().to_vec();
    out.extend([7; 40]);
    let at = u32::try_from(out.len()).unwrap();
    let list = directory(files);
    out.extend(&list);
    out.extend(end(
        u16::try_from(files.len()).unwrap(),
        u32::try_from(list.len()).unwrap(),
        at,
        b"",
    ));
    out
}

fn zip64(files: &[File]) -> Vec<u8> {
    let mut out = vec![7; 40];
    let list = directory(files);
    let start = out.len() as u64;
    out.extend(&list);
    let at = out.len() as u64;
    out.extend(END64.to_le_bytes());
    out.extend(44_u64.to_le_bytes());
    out.extend([0; 12]);
    out.extend((files.len() as u64).to_le_bytes());
    out.extend((files.len() as u64).to_le_bytes());
    out.extend((list.len() as u64).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(LOCATOR64.to_le_bytes());
    out.extend([0; 4]);
    out.extend(at.to_le_bytes());
    out.extend([1, 0, 0, 0]);
    out.extend(end(u16::MAX, u32::MAX, u32::MAX, b""));
    out
}

fn names(bytes: &[u8]) -> Vec<String> {
    zip_entries(bytes)
        .unwrap()
        .entries
        .into_iter()
        .map(|entry| entry.name)
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct Row {
    depth: usize,
    name: String,
    size: Option<u64>,
}

fn row(depth: usize, name: &str, size: Option<u64>) -> Row {
    Row {
        depth,
        name: name.to_owned(),
        size,
    }
}

fn walk(folder: &Folder, entries: &[Entry], depth: usize, rows: &mut Vec<Row>) {
    for (name, inner) in &folder.folders {
        rows.push(row(depth, &name.1, None));
        assert!(folder.at(std::slice::from_ref(name)).is_some());
        walk(inner, entries, depth + 1, rows);
    }
    for (name, at) in &folder.files {
        rows.push(row(depth, &name.1, Some(entries[*at].size)));
    }
}

fn rows(entries: &[Entry]) -> Vec<Row> {
    let mut rows = Vec::new();
    walk(&folders(entries), entries, 0, &mut rows);
    rows
}

fn hostile_name() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        proptest::collection::vec(any::<u8>(), 0..40),
        proptest::collection::vec(prop_oneof![Just(b'/'), Just(b'.'), Just(b'\\')], 0..200),
        Just(b"a/".repeat(20_000)),
    ]
}

fn some_file() -> impl Strategy<Value = File> {
    (hostile_name(), any::<u32>(), any::<u64>(), any::<bool>()).prop_map(
        |(name, compressed, size, zip64)| File {
            name,
            size: if zip64 {
                size
            } else {
                u64::from(compressed) / 3
            },
            compressed: u64::from(compressed),
            flags: 0,
            zip64,
        },
    )
}

fn read_all(bytes: &[u8]) {
    if let Ok(listing) = zip_entries(bytes) {
        assert!(listing.entries.len() <= ENTRIES);
        let rows = rows(&listing.entries);
        assert!(rows.iter().all(|row| row.depth <= 8));
        assert!(rows.iter().all(|row| row.name.chars().count() <= 121));
        assert!(
            rows.iter()
                .all(|row| !row.name.is_empty() && !row.name.chars().any(char::is_control))
        );
        for entry in &listing.entries {
            let _ = opens(entry);
            if let Some(content) = unpacked(bytes, &listing, entry) {
                assert!(content.len() <= OPENED_CAP);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_damaged_zip_never_panics(
        files in proptest::collection::vec(some_file(), 0..5),
        wide in any::<bool>(),
        hits in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..12),
        cut in any::<prop::sample::Index>(),
        cuts in any::<bool>(),
    ) {
        let mut bytes = if wide { zip64(&files) } else { zip(&files) };
        for (at, byte) in hits {
            let at = at.index(bytes.len());
            bytes[at] = byte;
        }
        if cuts {
            bytes.truncate(cut.index(bytes.len()));
        }
        read_all(&bytes);
    }
}

#[test]
fn a_claimed_count_or_size_is_not_believed() {
    let list = directory(&[file("a.txt", 3)]);
    let length = u32::try_from(list.len()).unwrap();
    let claim = |count, size| {
        let mut bytes = list.clone();
        bytes.extend(end(count, size, 0, b""));
        bytes
    };
    assert_eq!(names(&claim(65_000, length)), ["a.txt"]);
    assert_eq!(zip_entries(&claim(1, u32::MAX - 1)), Err(ZipError::Damaged));
    assert_eq!(zip_entries(&claim(1, length - 1)), Err(ZipError::Damaged));

    let mut four_billion = zip64(&[file("a.txt", 3)]);
    let at = four_billion.len() - 22 - 20 - 56 + 24;
    four_billion[at..at + 16].fill(0xff);
    assert_eq!(names(&four_billion), ["a.txt"]);
    let size = at + 16;
    four_billion[size..size + 8].fill(0xff);
    assert_eq!(zip_entries(&four_billion), Err(ZipError::Damaged));
}
