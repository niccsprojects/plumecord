use std::collections::BTreeMap;

const MAGIC: &[u8; 8] = b"PLMSETUP";
const TRAILER: usize = 16;

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend(bytes);
}

#[must_use]
pub fn pack(exe: &[u8], assets: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut out = exe.to_vec();
    let start = out.len() as u64;
    for (name, bytes) in assets {
        put(&mut out, name.as_bytes());
        put(&mut out, bytes);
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

#[must_use]
pub fn unpack(file: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let (body, trailer) = file.split_at_checked(file.len().checked_sub(TRAILER)?)?;
    let (start, magic) = trailer.split_at(8);
    if magic != MAGIC {
        return None;
    }
    let start = usize::try_from(u64::from_le_bytes(start.try_into().ok()?)).ok()?;
    let mut rest = body.get(start..)?;
    let mut assets = BTreeMap::new();
    while !rest.is_empty() {
        let (name, tail) = take(rest)?;
        let (bytes, tail) = take(tail)?;
        assets.insert(String::from_utf8(name.to_vec()).ok()?, bytes.to_vec());
        rest = tail;
    }
    Some(assets)
}
