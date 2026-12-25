#[path = "../../../modules/media-viewer/src/files.rs"]
mod files;

use files::{
    ENTRIES, Entry, Folder, OPENED_CAP, Opens, ZIP_CAP, ZipError, file_name, folders, gif_alt,
    is_gif, is_zip, opening, opens, size_text, title, unpacked, zip_entries,
};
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

fn shown(bytes: &[u8]) -> Vec<Row> {
    rows(&zip_entries(bytes).unwrap().entries)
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

    #[test]
    fn any_end_record_never_panics(
        before in proptest::collection::vec(any::<u8>(), 0..200),
        count in any::<u16>(),
        size in prop_oneof![any::<u32>(), 0..300_u32],
        offset in any::<u32>(),
        comment in proptest::collection::vec(any::<u8>(), 0..60),
    ) {
        let mut bytes = before;
        bytes.extend(end(count, size, offset, &comment));
        read_all(&bytes);
    }

    #[test]
    fn every_file_of_a_sound_zip_is_listed(files in proptest::collection::vec(some_file(), 0..30), wide in any::<bool>()) {
        let bytes = if wide { zip64(&files) } else { zip(&files) };
        let listing = zip_entries(&bytes).unwrap();
        prop_assert!(!listing.more);
        prop_assert_eq!(listing.entries.len(), files.len());
        for (entry, file) in listing.entries.iter().zip(&files) {
            prop_assert_eq!(entry.size, file.size);
            prop_assert_eq!(entry.compressed, file.compressed);
            prop_assert_eq!(entry.dir, file.name.ends_with(b"/"));
            prop_assert_eq!(&entry.name, &String::from_utf8_lossy(&file.name));
        }
    }
}

#[test]
fn entry_count_is_capped() {
    let files = |count: usize| -> Vec<File> {
        (0..count).map(|at| file(&format!("{at}.txt"), 1)).collect()
    };
    let exact = zip_entries(&zip(&files(1_000))).unwrap();
    assert_eq!((exact.entries.len(), exact.more), (1_000, false));
    let over = zip_entries(&zip(&files(1_001))).unwrap();
    assert_eq!((over.entries.len(), over.more), (1_000, true));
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

#[test]
fn encrypted_is_named() {
    for flags in [1, 1 << 13] {
        let locked = File {
            flags,
            ..file("secret.txt", 9)
        };
        assert_eq!(
            zip_entries(&zip(&[file("a.txt", 1), locked])),
            Err(ZipError::Encrypted)
        );
    }
}

#[test]
fn what_is_no_zip_is_named() {
    for bytes in [&b""[..], b"PK", b"%PDF-1.7 not a zip at all, only text"] {
        assert_eq!(zip_entries(bytes), Err(ZipError::NotZip));
    }
    let whole = zip(&[file("a.txt", 1)]);
    assert_eq!(
        zip_entries(&whole[..whole.len() - 5]),
        Err(ZipError::Damaged)
    );
    assert_eq!(ZipError::Encrypted.text(), "This zip is encrypted");
}

#[test]
fn a_comment_or_bytes_before_the_zip_do_not_hide_it() {
    let list = directory(&[file("a.txt", 3)]);
    let length = u32::try_from(list.len()).unwrap();
    for comment in [vec![b'x'; 65_535], END.to_le_bytes().repeat(30)] {
        let mut bytes = b"MZ a program in front".to_vec();
        bytes.extend(&list);
        bytes.extend(end(1, length, 0, &comment));
        assert_eq!(names(&bytes), ["a.txt"]);
    }
    let empty = zip_entries(&end(0, 0, 0, b"")).unwrap();
    assert_eq!(empty.entries, []);
}

#[test]
fn names_with_dot_dot_are_only_text() {
    let bytes = zip(&[
        file(r"..\..\x.exe", 1),
        file("../../etc/passwd", 2),
        file("C:/a\u{202e}gpj.exe", 3),
        file("line\nbreak\0.txt", 4),
    ]);
    assert_eq!(
        shown(&bytes),
        [
            row(0, "..", None),
            row(1, "..", None),
            row(2, "etc", None),
            row(3, "passwd", Some(2)),
            row(2, "x.exe", Some(1)),
            row(0, "C:", None),
            row(1, "a\u{fffd}gpj.exe", Some(3)),
            row(0, "line\u{fffd}break\u{fffd}.txt", Some(4)),
        ]
    );
}

#[test]
fn folders_come_first_and_both_by_name() {
    let bytes = zip(&[
        file("b.txt", 2_048),
        file("A.txt", 5),
        file("src/main.rs", 10),
        file("docs/", 0),
        file("src/bin/", 0),
        file("src/Lib.rs", 20),
    ]);
    assert_eq!(
        shown(&bytes),
        [
            row(0, "docs", None),
            row(0, "src", None),
            row(1, "bin", None),
            row(1, "Lib.rs", Some(20)),
            row(1, "main.rs", Some(10)),
            row(0, "A.txt", Some(5)),
            row(0, "b.txt", Some(2_048)),
        ]
    );
}

#[test]
fn a_size_reads_like_the_originals() {
    for (bytes, text) in [
        (0, "(0 B)"),
        (1_023, "(1023 B)"),
        (1_024, "(1.00 KB)"),
        (1_258_291, "(1.20 MB)"),
        (3 << 30, "(3072.00 MB)"),
    ] {
        assert_eq!(size_text(bytes), text);
    }
}

#[test]
fn only_small_texts_and_pictures_open() {
    let how =
        |name: &str, size: u64| opens(&zip_entries(&zip(&[file(name, size)])).unwrap().entries[0]);
    assert_eq!(how("a/notes.TXT", 5), Some(Opens::Text));
    assert_eq!(how("a/cat.png", 5), Some(Opens::Picture));
    for (name, size) in [
        ("run.exe", 5),
        ("noextension", 5),
        ("big.txt", OPENED_CAP as u64 + 1),
    ] {
        assert_eq!(how(name, size), None, "{name}");
    }
    assert_eq!(file_name("a/b/c.txt"), "c.txt");
}

#[test]
fn a_long_text_opens_with_its_beginning() {
    assert_eq!(opening("one\ntwo"), ("one\ntwo", true));
    let long = "line\n".repeat(5_000);
    let (start, all) = opening(&long);
    assert!(!all && long.starts_with(start) && start.len() < long.len());
    let wide = "\u{e4}".repeat(500_000);
    let (start, all) = opening(&wide);
    assert!(!all && wide.starts_with(start) && start.len() < wide.len());
}

#[test]
fn tenor_slug_becomes_tags() {
    assert_eq!(
        gif_alt("https://tenor.com/view/happy-cat-dance-gif-12345678").as_deref(),
        Some("GIF - happy cat dance")
    );
    assert_eq!(
        gif_alt("https://tenor.com/view/caf%C3%A9-time-gif-9?utm=1#x").as_deref(),
        Some("GIF - café time")
    );
}

#[test]
fn file_name_becomes_words() {
    assert_eq!(
        gif_alt("party_parrot-2.gif").as_deref(),
        Some("GIF - party parrot")
    );
    assert_eq!(
        gif_alt("https://cdn.discordapp.com/attachments/1/2/slow%20clap.GIF?ex=1").as_deref(),
        Some("GIF - slow clap")
    );
    for nameless in ["", "https://tenor.com/", "1234.gif", "%%%", "%ff%fe.gif"] {
        assert_eq!(gif_alt(nameless), None, "{nameless}");
    }
    let long = gif_alt(&"word-".repeat(5_000)).unwrap();
    assert_eq!(long.matches("word").count(), 20);
    assert!(gif_alt(&"x".repeat(9_000)).unwrap().chars().count() <= 310);
}

#[test]
fn a_zip_and_a_gif_are_known_by_name_or_type() {
    assert_eq!(ZIP_CAP, 50 << 20);
    assert!(is_zip("a.ZIP", None) && is_zip("a", Some("application/zip")));
    assert!(!is_zip("zip", None) && !is_zip("a.zip.exe", Some("application/octet-stream")));
    assert!(is_gif("a.gif", None) && is_gif("a", Some("image/gif")));
    assert!(!is_gif("a.gif.png", Some("image/png")));
}

#[test]
fn a_title_shows_no_control_characters() {
    assert_eq!(title("a\nb\u{202e}.zip"), "a\u{fffd}b\u{fffd}.zip");
}
