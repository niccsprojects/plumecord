use std::collections::BTreeMap;

pub const ZIP_CAP: usize = 25 << 20;
const ENTRIES: usize = 1_000;
const DEEPEST: usize = 8;
const NAME_CHARS: usize = 120;
const END: &[u8] = b"PK\x05\x06";
const END_BYTES: usize = 22;
const END64: &[u8] = b"PK\x06\x06";
const END64_BYTES: usize = 56;
const LOCATOR64: &[u8] = b"PK\x06\x07";
const LOCATOR64_BYTES: usize = 20;
const CENTRAL: &[u8] = b"PK\x01\x02";
const CENTRAL_BYTES: usize = 46;
const LOCAL: &[u8] = b"PK\x03\x04";
const ENCRYPTED: u16 = 1 | 1 << 13;
const WIDE: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub compressed: u64,
    pub dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub more: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZipError {
    NotZip,
    Damaged,
    Encrypted,
}

impl ZipError {
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::NotZip => "This is not a zip file",
            Self::Damaged => "This zip is damaged",
            Self::Encrypted => "This zip is encrypted",
        }
    }
}

fn slice(bytes: &[u8], at: usize, len: usize) -> Option<&[u8]> {
    bytes.get(at..at.checked_add(len)?)
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    slice(bytes, at, N)?.try_into().ok()
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    array(bytes, at).map(u16::from_le_bytes)
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    array(bytes, at).map(u32::from_le_bytes)
}

fn long(bytes: &[u8], at: usize) -> Option<u64> {
    array(bytes, at).map(u64::from_le_bytes)
}

fn end_record(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(END_BYTES)?;
    let first = last.saturating_sub(usize::from(u16::MAX));
    (first..=last).rev().find(|&at| {
        slice(bytes, at, END.len()) == Some(END)
            && short(bytes, at + 20)
                .is_some_and(|comment| at + END_BYTES + usize::from(comment) == bytes.len())
    })
}

fn wide_end_record(bytes: &[u8], end: usize) -> Option<usize> {
    let locator = end.checked_sub(LOCATOR64_BYTES)?;
    if slice(bytes, locator, LOCATOR64.len()) != Some(LOCATOR64) {
        return None;
    }
    let at = locator.checked_sub(END64_BYTES)?;
    (slice(bytes, at, END64.len()) == Some(END64)).then_some(at)
}

fn directory(bytes: &[u8]) -> Result<&[u8], ZipError> {
    let Some(end) = end_record(bytes) else {
        return Err(if bytes.starts_with(LOCAL) {
            ZipError::Damaged
        } else {
            ZipError::NotZip
        });
    };
    let (stop, size) = wide_end_record(bytes, end).map_or_else(
        || (end, word(bytes, end + 12).map(u64::from)),
        |wide| (wide, long(bytes, wide + 40)),
    );
    size.and_then(|size| usize::try_from(size).ok())
        .and_then(|size| bytes.get(stop.checked_sub(size)?..stop))
        .ok_or(ZipError::Damaged)
}

fn wide_sizes(mut extra: &[u8], size: u32, compressed: u32) -> Option<(u64, u64)> {
    if size != WIDE && compressed != WIDE {
        return Some((size.into(), compressed.into()));
    }
    let field = loop {
        let len = usize::from(short(extra, 2)?);
        let field = slice(extra, 4, len)?;
        if short(extra, 0)? == 1 {
            break field;
        }
        extra = &extra[4 + len..];
    };
    let mut at = 0;
    let mut wide = |narrow: u32| {
        if narrow != WIDE {
            return Some(narrow.into());
        }
        let value = long(field, at)?;
        at += 8;
        Some(value)
    };
    Some((wide(size)?, wide(compressed)?))
}

fn entry(rest: &[u8]) -> Option<(Entry, u16, &[u8])> {
    if !rest.starts_with(CENTRAL) {
        return None;
    }
    let name_len = usize::from(short(rest, 28)?);
    let extra_len = usize::from(short(rest, 30)?);
    let comment_len = usize::from(short(rest, 32)?);
    let name = slice(rest, CENTRAL_BYTES, name_len)?;
    let extra = slice(rest, CENTRAL_BYTES + name_len, extra_len)?;
    let next = rest.get(CENTRAL_BYTES + name_len + extra_len + comment_len..)?;
    let (size, compressed) = wide_sizes(extra, word(rest, 24)?, word(rest, 20)?)?;
    let entry = Entry {
        name: String::from_utf8_lossy(name).into_owned(),
        size,
        compressed,
        dir: name.ends_with(b"/"),
    };
    Some((entry, short(rest, 8)?, next))
}

pub fn zip_entries(bytes: &[u8]) -> Result<Listing, ZipError> {
    let mut rest = directory(bytes)?;
    let mut entries = Vec::new();
    while !rest.is_empty() {
        if entries.len() == ENTRIES {
            return Ok(Listing {
                entries,
                more: true,
            });
        }
        let (found, flags, next) = entry(rest).ok_or(ZipError::Damaged)?;
        if flags & ENCRYPTED != 0 {
            return Err(ZipError::Encrypted);
        }
        entries.push(found);
        rest = next;
    }
    Ok(Listing {
        entries,
        more: false,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub name: String,
    pub size: Option<u64>,
}

type Name = (String, String);

#[derive(Default)]
struct Folder {
    folders: BTreeMap<Name, Self>,
    files: Vec<(Name, u64)>,
}

impl Folder {
    fn list(self, depth: usize, out: &mut Vec<Row>) {
        for ((_, name), folder) in self.folders {
            out.push(Row {
                depth,
                name,
                size: None,
            });
            folder.list(depth + 1, out);
        }
        let mut files = self.files;
        files.sort_unstable();
        out.extend(files.into_iter().map(|((_, name), size)| Row {
            depth,
            name,
            size: Some(size),
        }));
    }
}

const fn hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

fn shown_name(part: &str) -> Name {
    let mut letters = part
        .chars()
        .map(|letter| if hidden(letter) { '\u{fffd}' } else { letter });
    let mut name = letters.by_ref().take(NAME_CHARS).collect::<String>();
    if letters.next().is_some() {
        name.push('…');
    }
    (name.to_lowercase(), name)
}

#[must_use]
pub fn rows(entries: &[Entry]) -> Vec<Row> {
    let mut root = Folder::default();
    for entry in entries {
        let path = entry.name.trim_matches('/');
        let mut parts = path
            .splitn(DEEPEST + 1, '/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let file = if entry.dir {
            None
        } else {
            Some(parts.pop().unwrap_or("?"))
        };
        let folder = parts
            .into_iter()
            .take(DEEPEST)
            .fold(&mut root, |folder, part| {
                folder.folders.entry(shown_name(part)).or_default()
            });
        if let Some(file) = file {
            folder.files.push((shown_name(file), entry.size));
        }
    }
    let mut out = Vec::new();
    root.list(0, &mut out);
    out
}

#[must_use]
pub fn summary(listing: &Listing) -> String {
    if listing.more {
        return "Showing the first 1,000 entries".to_owned();
    }
    let files = listing.entries.iter().filter(|entry| !entry.dir);
    let (count, size) = files.fold((0_usize, 0_u64), |(count, size), entry| {
        (count + 1, size.saturating_add(entry.size))
    });
    match count {
        0 if listing.entries.is_empty() => "This zip is empty".to_owned(),
        1 => format!("1 file, {} unpacked", bytes_text(size)),
        _ => format!("{count} files, {} unpacked", bytes_text(size)),
    }
}

#[must_use]
pub fn bytes_text(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut unit = 0;
    let mut scale = 1_u128;
    while u128::from(bytes) >= scale * 1_024 && unit + 1 < UNITS.len() {
        scale *= 1_024;
        unit += 1;
    }
    let whole = (u128::from(bytes) * 10 + scale / 2) / scale;
    let (whole, tenth) = (whole / 10, whole % 10);
    if tenth == 0 {
        format!("{whole} {}", UNITS[unit])
    } else {
        format!("{whole}.{tenth} {}", UNITS[unit])
    }
}

fn decoded(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(if byte == b'%' {
            let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
            let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(out).ok()
}

#[must_use]
pub fn is_zip(name: &str, content_type: Option<&str>) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("zip"))
        || matches!(
            content_type,
            Some("application/zip" | "application/x-zip-compressed")
        )
}

#[must_use]
pub fn is_gif(name: &str, content_type: Option<&str>) -> bool {
    content_type == Some("image/gif")
        || name
            .rsplit_once('.')
            .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("gif"))
}

#[must_use]
pub fn is_discords(url: &str) -> bool {
    [
        "https://cdn.discordapp.com/",
        "https://media.discordapp.net/",
    ]
    .iter()
    .any(|host| url.starts_with(host))
}

#[must_use]
pub fn title(name: &str) -> String {
    shown_name(name).1
}

#[must_use]
pub fn json_text(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' | '\\' => out.extend(['\\', letter]),
            letter if letter.is_control() => out.push(' '),
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}

#[must_use]
pub fn gif_alt(from: &str) -> Option<String> {
    const WORDS: usize = 20;
    const LETTERS: usize = 300;
    let path = from.split(['?', '#']).next()?;
    let name = decoded(path.rsplit('/').next()?)?;
    let stem = name
        .rsplit_once('.')
        .filter(|(_, extension)| extension.eq_ignore_ascii_case("gif"))
        .map_or(name.as_str(), |(stem, _)| stem);
    let letters = stem
        .chars()
        .filter(|letter| !letter.is_ascii_digit() && !hidden(*letter))
        .collect::<String>();
    let mut words = letters
        .split([',', '-', '_', ' '])
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .take(WORDS)
        .collect::<Vec<_>>();
    if words
        .last()
        .is_some_and(|word| word.eq_ignore_ascii_case("gif"))
    {
        words.pop();
    }
    let tags = words.join(" ").chars().take(LETTERS).collect::<String>();
    (!tags.is_empty()).then(|| format!("GIF - {tags}"))
}
