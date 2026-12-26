use std::io::{self, BufReader, Read, Seek, SeekFrom};

use serde_json::Value;

use crate::wallpaper::{MAX_SOURCE, dimensions};

const MAX_FILES: u32 = 20_000;
const MAX_NAME: u32 = 512;
const MAX_JSON: u64 = 8 << 20;
const HEAD: u64 = 512 << 10;
const BODY: usize = 46;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scene {
    pub size: (u32, u32),
    pub layers: usize,
    pub at: u64,
    pub len: u64,
}

struct Package<R> {
    reader: BufReader<R>,
    files: Vec<(String, u64, u64)>,
    base: u64,
}

fn word<R: Read>(reader: &mut R) -> io::Result<u32> {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn text<R: Read>(reader: &mut R) -> Option<String> {
    let len = word(reader).ok().filter(|len| *len <= MAX_NAME)?;
    let mut bytes = vec![0; usize::try_from(len).ok()?];
    reader.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

impl<R: Read + Seek> Package<R> {
    fn open(reader: R) -> Option<Self> {
        let mut reader = BufReader::new(reader);
        if !text(&mut reader)?.starts_with("PKGV") {
            return None;
        }
        let count = word(&mut reader).ok().filter(|count| *count <= MAX_FILES)?;
        let mut files = Vec::new();
        for _ in 0..count {
            let name = text(&mut reader)?;
            let at = word(&mut reader).ok()?;
            let len = word(&mut reader).ok()?;
            files.push((name, at.into(), len.into()));
        }
        let base = reader.stream_position().ok()?;
        Some(Self {
            reader,
            files,
            base,
        })
    }

    fn find(&self, name: &str) -> Option<(u64, u64)> {
        self.files
            .iter()
            .find(|(known, ..)| known == name)
            .map(|&(_, at, len)| (self.base + at, len))
    }

    fn read(&mut self, at: u64, len: u64) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        self.reader.seek(SeekFrom::Start(at)).ok()?;
        self.reader
            .by_ref()
            .take(len)
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() as u64 == len).then_some(bytes)
    }

    fn json(&mut self, name: &str) -> Option<Value> {
        let (at, len) = self.find(name).filter(|(_, len)| *len <= MAX_JSON)?;
        serde_json::from_slice(&self.read(at, len)?).ok()
    }
}

pub fn background<R: Read + Seek>(reader: R) -> Option<Scene> {
    let mut package = Package::open(reader)?;
    let scene = package.json("scene.json")?;
    let images: Vec<&str> = scene
        .get("objects")?
        .as_array()?
        .iter()
        .filter_map(|object| object.get("image")?.as_str())
        .collect();
    let model = package.json(images.first()?)?;
    let material = package.json(model.get("material")?.as_str()?)?;
    let texture = material
        .pointer("/passes/0/textures/0")?
        .as_str()
        .map(|name| format!("materials/{name}.tex"))?;
    let (at, len) = package.find(&texture)?;
    let head = package.read(at, len.min(128))?;
    let extra = match head.get(BODY..BODY + 8)? {
        b"TEXB0003" => 0,
        b"TEXB0004" => 4,
        _ => return None,
    };
    let start = BODY + 9 + 8 + extra + 20;
    let kept = u64::from(u32::from_le_bytes(
        head.get(start..start + 4)?.try_into().ok()?,
    ));
    let start = start as u64 + 4;
    if kept > MAX_SOURCE as u64 || start + kept > len {
        return None;
    }
    let picture = package.read(at + start, kept.min(HEAD))?;
    Some(Scene {
        size: dimensions(&picture).ok()?,
        layers: images.len(),
        at: at + start,
        len: kept,
    })
}
