use std::collections::HashMap;

use crate::emoji_names::STEMS;
use crate::emoji_picture::Picture;

const PICTURE: u32 = 0xfe0f;
const FRAME: u32 = 0x2b1b;
const LIGATURES: u16 = 4;
const EXTENSION: u16 = 7;

pub struct Glyphs {
    emoji: HashMap<u32, (u32, &'static str)>,
    frame: u32,
}

#[derive(Clone, Copy)]
struct Table<'a>(&'a [u8]);

type Ligatures = HashMap<u32, Vec<(Vec<u32>, u32)>>;

impl Table<'_> {
    fn short(self, at: usize) -> Option<u16> {
        let bytes = self.0.get(at..at.checked_add(2)?)?;
        Some(u16::from_be_bytes(bytes.try_into().ok()?))
    }

    fn count(self, at: usize) -> Option<usize> {
        self.short(at).map(usize::from)
    }

    fn long(self, at: usize) -> Option<u32> {
        let bytes = self.0.get(at..at.checked_add(4)?)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    }

    fn from(self, at: usize) -> Option<Self> {
        self.0.get(at..).map(Self)
    }

    fn next(self, at: usize) -> Option<Self> {
        self.from(self.count(at)?)
    }

    fn far(self, at: usize) -> Option<Self> {
        self.from(usize::try_from(self.long(at)?).ok()?)
    }

    fn named(self, tag: [u8; 4]) -> Option<Self> {
        (0..self.count(4)?)
            .map(|index| 12 + index * 16)
            .find(|&at| self.0.get(at..at + 4) == Some(&tag[..]))
            .and_then(|at| self.far(at + 8))
    }
}

fn characters(font: Table<'_>) -> Option<Vec<[u32; 3]>> {
    let cmap = font.named(*b"cmap")?;
    let table = (0..cmap.count(2)?)
        .filter_map(|index| cmap.far(8 + index * 8))
        .find(|table| table.short(0) == Some(12))?;
    let groups = usize::try_from(table.long(12)?).ok()?;
    (0..groups)
        .map(|index| {
            let at = 16 + index * 12;
            Some([table.long(at)?, table.long(at + 4)?, table.long(at + 8)?])
        })
        .collect()
}

fn covered(table: Table<'_>) -> Option<Vec<u32>> {
    let count = table.count(2)?;
    if table.short(0)? == 1 {
        return (0..count)
            .map(|index| table.short(4 + index * 2).map(u32::from))
            .collect();
    }
    let mut out = Vec::new();
    for index in 0..count {
        let at = 4 + index * 6;
        out.extend(u32::from(table.short(at)?)..=u32::from(table.short(at + 2)?));
    }
    Some(out)
}

fn joined(lookup: Table<'_>) -> Option<Ligatures> {
    let mut out = Ligatures::new();
    for index in 0..lookup.count(4)? {
        let mut table = lookup.next(6 + index * 2)?;
        let mut kind = lookup.short(0)?;
        if kind == EXTENSION {
            kind = table.short(2)?;
            table = table.far(4)?;
        }
        if kind != LIGATURES {
            return None;
        }
        for (index, first) in covered(table.next(2)?)?.into_iter().enumerate() {
            let set = table.next(6 + index * 2)?;
            for index in 0..set.count(0)? {
                let ligature = set.next(2 + index * 2)?;
                let rest = (1..ligature.count(2)?)
                    .map(|part| ligature.short(2 + part * 2).map(u32::from))
                    .collect::<Option<Vec<_>>>()?;
                out.entry(first)
                    .or_default()
                    .push((rest, ligature.short(0)?.into()));
            }
        }
    }
    Some(out)
}

fn ligatures(font: Table<'_>) -> Option<Vec<Ligatures>> {
    let gsub = font.named(*b"GSUB")?;
    let (features, lookups) = (gsub.next(6)?, gsub.next(8)?);
    let mut used = Vec::new();
    for index in 0..features.count(0)? {
        let feature = features.next(6 + index * 6)?;
        for index in 0..feature.count(2)? {
            used.push(feature.count(4 + index * 2)?);
        }
    }
    used.sort_unstable();
    used.dedup();
    Some(
        used.into_iter()
            .filter_map(|index| joined(lookups.next(2 + index * 2)?))
            .collect(),
    )
}

fn join(glyphs: &[u32], ligatures: &Ligatures) -> Vec<u32> {
    let mut out = Vec::new();
    let mut rest = glyphs;
    while let Some((&first, after)) = rest.split_first() {
        let found = ligatures
            .get(&first)
            .and_then(|all| all.iter().find(|(parts, _)| after.starts_with(parts)));
        let (glyph, used) = found.map_or((first, 0), |(parts, glyph)| (*glyph, parts.len()));
        out.push(glyph);
        rest = &after[used..];
    }
    out
}

impl Glyphs {
    #[must_use]
    pub fn read(font: &[u8]) -> Option<Self> {
        let font = Table(font);
        let characters = characters(font)?;
        let ligatures = ligatures(font).unwrap_or_default();
        let glyph = |point: u32| {
            characters
                .iter()
                .find(|[from, to, _]| (*from..=*to).contains(&point))
                .and_then(|[from, _, glyph]| glyph.checked_add(point - from))
        };
        let single = |points: &[u32]| {
            let glyphs = points
                .iter()
                .map(|&point| glyph(point))
                .collect::<Option<Vec<_>>>()?;
            match ligatures.iter().fold(glyphs, |now, step| join(&now, step))[..] {
                [glyph] => Some(glyph),
                _ => None,
            }
        };
        let mut emoji = HashMap::new();
        for (index, (stem, name, _)) in (0..).zip(STEMS) {
            let points = stem
                .split('-')
                .map(|point| u32::from_str_radix(point, 16).ok())
                .collect::<Option<Vec<_>>>()?;
            let plain = points
                .iter()
                .copied()
                .filter(|&point| point != PICTURE)
                .collect::<Vec<_>>();
            if let Some(glyph) = single(&plain).or_else(|| single(&points)) {
                emoji.entry(glyph).or_insert((index, *name));
            }
        }
        Some(Self {
            emoji,
            frame: glyph(FRAME)?,
        })
    }

    #[must_use]
    pub fn emoji(&self, glyph: u32) -> Option<(u32, &'static str)> {
        self.emoji.get(&glyph).copied()
    }

    #[must_use]
    pub const fn frame(&self) -> u32 {
        self.frame
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.emoji.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.emoji.is_empty()
    }
}

fn inked(tile: &[u8], width: usize) -> Option<[usize; 4]> {
    let mut found: Option<[usize; 4]> = None;
    for (index, pixel) in tile.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] > 0 {
            let (x, y) = (index % width, index / width);
            let [left, top, right, bottom] = found.unwrap_or([x, y, x, y]);
            found = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
        }
    }
    found.map(|[left, top, right, bottom]| [left, top, right + 1 - left, bottom + 1 - top])
}

#[must_use]
pub fn draw(picture: &Picture, tile: &mut [u8], width: usize) -> bool {
    let Some(ink) = (width > 0).then(|| inked(tile, width)).flatten() else {
        return false;
    };
    tile.fill(0);
    picture.glyph(tile, width, ink);
    true
}
