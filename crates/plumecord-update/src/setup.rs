use std::collections::BTreeMap;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

const MAGIC: &[u8; 8] = b"PLMSETU2";
const PLAIN: &[u8; 8] = b"PLMSETUP";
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

fn stored<'a>(exe: &[u8], from: &'a [u8]) -> Option<(Vec<u8>, &'a [u8])> {
    let (&kind, rest) = from.split_first()?;
    match kind {
        SAME_AS_EXE => Some((exe.to_vec(), rest)),
        DEFLATED => {
            let (len, rest) = rest.split_at_checked(8)?;
            let (bytes, rest) = take(rest)?;
            let len = u64::from_le_bytes(len.try_into().ok()?);
            Some((inflate(bytes, len)?, rest))
        }
        _ => None,
    }
}

#[must_use]
pub fn unpack(file: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let (body, trailer) = file.split_at_checked(file.len().checked_sub(TRAILER)?)?;
    let (start, magic) = trailer.split_at(8);
    let plain = magic == PLAIN;
    if !plain && magic != MAGIC {
        return None;
    }
    let start = usize::try_from(u64::from_le_bytes(start.try_into().ok()?)).ok()?;
    let (exe, mut rest) = body.split_at_checked(start)?;
    let mut assets = BTreeMap::new();
    while !rest.is_empty() {
        let (name, tail) = take(rest)?;
        let (bytes, tail) = if plain {
            let (bytes, tail) = take(tail)?;
            (bytes.to_vec(), tail)
        } else {
            stored(exe, tail)?
        };
        assets.insert(String::from_utf8(name.to_vec()).ok()?, bytes);
        rest = tail;
    }
    Some(assets)
}
