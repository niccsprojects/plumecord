use std::collections::BTreeMap;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

const MAGIC: &[u8; 8] = b"PLMSETU2";
const TRAILER: usize = 16;
const SAME_AS_EXE: u8 = 1;
const DEFLATED: u8 = 2;

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend(bytes);
}

fn deflate(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(bytes)
        .and_then(|()| encoder.finish())
        .expect("a Vec takes every byte")
}

fn inflate(bytes: &[u8], len: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    DeflateDecoder::new(bytes)
        .take(len.checked_add(1)?)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 == len).then_some(out)
}

#[must_use]
pub fn pack(exe: &[u8], assets: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut out = exe.to_vec();
    let start = out.len() as u64;
    for (name, bytes) in assets {
        put(&mut out, name.as_bytes());
        if bytes == exe {
            out.push(SAME_AS_EXE);
            continue;
        }
        out.push(DEFLATED);
        out.extend((bytes.len() as u64).to_le_bytes());
        put(&mut out, &deflate(bytes));
    }
    out.extend(start.to_le_bytes());
    out.extend(MAGIC);
    out
}

fn take(from: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = from.split_at_checked(8)?;
    let len = usize::try_from(u64::from_le_bytes(len.try_into().ok()?)).ok()?;
    rest.split_at_checked(len)
}

enum Stored<'a> {
    SameAsExe,
    Deflated { len: u64, bytes: &'a [u8] },
}

impl Stored<'_> {
    fn unpacked(&self, exe: &[u8]) -> Option<Vec<u8>> {
        match self {
            Self::SameAsExe => Some(exe.to_vec()),
            Self::Deflated { len, bytes } => inflate(bytes, *len),
        }
    }

    const fn len(&self, exe: &[u8]) -> u64 {
        match self {
            Self::SameAsExe => exe.len() as u64,
            Self::Deflated { len, .. } => *len,
        }
    }
}

fn opened(file: &[u8]) -> Option<(&[u8], &[u8])> {
    let (body, trailer) = file.split_at_checked(file.len().checked_sub(TRAILER)?)?;
    let (start, magic) = trailer.split_at(8);
    if magic != MAGIC {
        return None;
    }
    let start = usize::try_from(u64::from_le_bytes(start.try_into().ok()?)).ok()?;
    body.split_at_checked(start)
}

fn next(from: &[u8]) -> Option<(&str, Stored<'_>, &[u8])> {
    let (name, rest) = take(from)?;
    let name = std::str::from_utf8(name).ok()?;
    let (&kind, rest) = rest.split_first()?;
    match kind {
        SAME_AS_EXE => Some((name, Stored::SameAsExe, rest)),
        DEFLATED => {
            let (len, rest) = rest.split_at_checked(8)?;
            let len = u64::from_le_bytes(len.try_into().ok()?);
            let (bytes, rest) = take(rest)?;
            Some((name, Stored::Deflated { len, bytes }, rest))
        }
        _ => None,
    }
}

#[must_use]
pub fn unpack(file: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let (exe, mut rest) = opened(file)?;
    let mut assets = BTreeMap::new();
    while !rest.is_empty() {
        let (name, stored, tail) = next(rest)?;
        assets.insert(name.to_owned(), stored.unpacked(exe)?);
        rest = tail;
    }
    Some(assets)
}

#[must_use]
pub fn unpack_one(file: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let (exe, mut rest) = opened(file)?;
    while !rest.is_empty() {
        let (name, stored, tail) = next(rest)?;
        if name == wanted {
            return stored.unpacked(exe);
        }
        rest = tail;
    }
    None
}

pub(crate) fn find(
    file: &[u8],
    wanted: &mut dyn FnMut(&str) -> Option<u64>,
) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let Some((exe, mut rest)) = opened(file) else {
        return found;
    };
    while let Some((name, stored, tail)) = next(rest) {
        if wanted(name) == Some(stored.len(exe))
            && let Some(bytes) = stored.unpacked(exe)
        {
            found.insert(name.to_owned(), bytes);
        }
        rest = tail;
    }
    found
}
