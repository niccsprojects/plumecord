use std::collections::BTreeMap;

pub const ZIP_CAP: usize = 50 << 20;
pub const ENTRIES: usize = 1_000;
pub const OPENED_CAP: usize = 10 << 20;
const SHOWN_LINES: usize = 2_000;
const SHOWN_LETTERS: usize = 200_000;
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
const LOCAL_BYTES: usize = 30;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const ENCRYPTED: u16 = 1 | 1 << 13;
const WIDE: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub compressed: u64,
    pub dir: bool,
    method: u16,
    header: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub more: bool,
    lead: u64,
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

fn directory(bytes: &[u8]) -> Result<(&[u8], u64), ZipError> {
    let Some(end) = end_record(bytes) else {
        return Err(if bytes.starts_with(LOCAL) {
            ZipError::Damaged
        } else {
            ZipError::NotZip
        });
    };
    let (stop, size, stated) = wide_end_record(bytes, end).map_or_else(
        || {
            let field = |at| word(bytes, end + at).map(u64::from);
            (end, field(12), field(16))
        },
        |wide| (wide, long(bytes, wide + 40), long(bytes, wide + 48)),
    );
    size.and_then(|size| usize::try_from(size).ok())
        .and_then(|size| {
            let start = stop.checked_sub(size)?;
            let lead = u64::try_from(start).ok()?.checked_sub(stated?)?;
            Some((bytes.get(start..stop)?, lead))
        })
        .ok_or(ZipError::Damaged)
}

fn wide_fields(mut extra: &[u8], narrow: [u32; 3]) -> Option<[u64; 3]> {
    if !narrow.contains(&WIDE) {
        return Some(narrow.map(u64::from));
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
    let [size, compressed, header] = narrow;
    Some([wide(size)?, wide(compressed)?, wide(header)?])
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
    let narrow = [word(rest, 24)?, word(rest, 20)?, word(rest, 42)?];
    let [size, compressed, header] = wide_fields(extra, narrow)?;
    let entry = Entry {
        name: String::from_utf8_lossy(name).into_owned(),
        size,
        compressed,
        dir: name.ends_with(b"/"),
        method: short(rest, 10)?,
        header,
    };
    Some((entry, short(rest, 8)?, next))
}

pub fn zip_entries(bytes: &[u8]) -> Result<Listing, ZipError> {
    let (mut rest, lead) = directory(bytes)?;
    let mut entries = Vec::new();
    while !rest.is_empty() {
        if entries.len() == ENTRIES {
            return Ok(Listing {
                entries,
                more: true,
                lead,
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
        lead,
    })
}

#[must_use]
pub fn unpacked(zip: &[u8], listing: &Listing, entry: &Entry) -> Option<Vec<u8>> {
    let size = usize::try_from(entry.size)
        .ok()
        .filter(|&size| size <= OPENED_CAP)?;
    let header = usize::try_from(listing.lead.checked_add(entry.header)?).ok()?;
    if slice(zip, header, LOCAL.len()) != Some(LOCAL) {
        return None;
    }
    let names = usize::from(short(zip, header + 26)?) + usize::from(short(zip, header + 28)?);
    let packed = slice(
        zip,
        header + LOCAL_BYTES + names,
        usize::try_from(entry.compressed).ok()?,
    )?;
    let bytes = match entry.method {
        STORED => packed.to_vec(),
        DEFLATED => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, size).ok()?,
        _ => return None,
    };
    (bytes.len() == size).then_some(bytes)
}

pub type Name = (String, String);

#[derive(Default)]
pub struct Folder {
    pub folders: BTreeMap<Name, Self>,
    pub files: Vec<(Name, usize)>,
}

impl Folder {
    #[must_use]
    pub fn at(&self, path: &[Name]) -> Option<&Self> {
        path.iter()
            .try_fold(self, |folder, part| folder.folders.get(part))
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
pub fn folders(entries: &[Entry]) -> Folder {
    let mut root = Folder::default();
    for (at, entry) in entries.iter().enumerate() {
        let path = entry.name.replace('\\', "/");
        let mut parts = path
            .trim_matches('/')
            .splitn(DEEPEST + 1, '/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let file = (!entry.dir).then(|| parts.pop().unwrap_or("?"));
        let folder = parts
            .into_iter()
            .take(DEEPEST)
            .fold(&mut root, |folder, part| {
                folder.folders.entry(shown_name(part)).or_default()
            });
        if let Some(file) = file {
            folder.files.push((shown_name(file), at));
        }
    }
    sort(&mut root);
    root
}

fn sort(folder: &mut Folder) {
    folder.files.sort_unstable();
    folder.folders.values_mut().for_each(sort);
}

#[must_use]
#[expect(clippy::cast_precision_loss, reason = "two decimals of a file size")]
pub fn size_text(bytes: u64) -> String {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    match bytes {
        0..KB => format!("({bytes} B)"),
        KB..MB => format!("({:.2} KB)", bytes as f64 / KB as f64),
        _ => format!("({:.2} MB)", bytes as f64 / MB as f64),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Text,
    Picture,
}

#[must_use]
pub fn opens(entry: &Entry) -> Option<Opens> {
    const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
    const TEXTS: [&str; 28] = [
        "c", "cpp", "cs", "css", "csv", "go", "h", "html", "java", "js", "json", "jsx", "log",
        "lua", "md", "php", "py", "rs", "scss", "sh", "svg", "toml", "ts", "tsx", "txt", "xml",
        "yaml", "yml",
    ];
    if entry.size > OPENED_CAP as u64 || !matches!(entry.method, STORED | DEFLATED) {
        return None;
    }
    let (_, extension) = file_name(&entry.name).rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    if PICTURES.contains(&extension.as_str()) {
        Some(Opens::Picture)
    } else {
        TEXTS.contains(&extension.as_str()).then_some(Opens::Text)
    }
}

#[must_use]
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[must_use]
pub fn opening(text: &str) -> (&str, bool) {
    let lines = text
        .match_indices('\n')
        .nth(SHOWN_LINES - 1)
        .map_or(text.len(), |(at, _)| at);
    let end = text.floor_char_boundary(lines.min(SHOWN_LETTERS));
    (&text[..end], end == text.len())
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
