use std::collections::HashMap;

use crate::emoji_names::STEMS;
use crate::wallpaper::{decode_png, png_header};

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

#[expect(clippy::cast_precision_loss, reason = "sides of a small picture")]
fn shares(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f32 / to as f32;
    (0..to)
        .map(|at| {
            let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
            (0..from)
                .filter_map(|pixel| {
                    let share = end.min((pixel + 1) as f32) - start.max(pixel as f32);
                    (share > 0.0).then_some((pixel, share / step))
                })
                .collect()
        })
        .collect()
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and at most 255"
)]
pub fn draw(png: &[u8], tile: &mut [u8], width: usize) -> bool {
    let Some([left, top, wide, high]) = (width > 0).then(|| inked(tile, width)).flatten() else {
        return false;
    };
    let Some((picture_width, picture_height)) = png_header(png) else {
        return false;
    };
    let Ok((pixels, channels)) = decode_png(png, picture_width, picture_height) else {
        return false;
    };
    let from = [picture_width as usize, picture_height as usize];
    let to = if from[0] * high <= from[1] * wide {
        [(from[0] * high / from[1]).max(1), high]
    } else {
        [wide, (from[1] * wide / from[0]).max(1)]
    };
    let start = [left + (wide - to[0]) / 2, top + (high - to[1]) / 2];
    let (columns, rows) = (shares(from[0], to[0]), shares(from[1], to[1]));
    tile.fill(0);
    for (y, row) in rows.iter().enumerate() {
        for (x, column) in columns.iter().enumerate() {
            let mut sum = [0.0_f32; 4];
            for &(line, down) in row {
                for &(pixel, across) in column {
                    let at = (line * from[0] + pixel) * channels;
                    let color = &pixels[at..at + channels];
                    let (rgb, alpha) = match *color {
                        [red, green, blue, alpha] => ([red, green, blue], alpha),
                        [red, green, blue] => ([red, green, blue], u8::MAX),
                        [gray, alpha] => ([gray; 3], alpha),
                        [gray] => ([gray; 3], u8::MAX),
                        _ => return false,
                    };
                    let alpha = f32::from(alpha) * down * across;
                    for (sum, part) in sum.iter_mut().zip(rgb) {
                        *sum = f32::from(part).mul_add(alpha, *sum);
                    }
                    sum[3] += alpha;
                }
            }
            let [red, green, blue, alpha] = sum;
            if alpha > 0.0 {
                let at = ((start[1] + y) * width + start[0] + x) * 4;
                let part = |sum: f32| (sum / alpha).round().min(255.0) as u8;
                tile[at..at + 4].copy_from_slice(&[
                    part(blue),
                    part(green),
                    part(red),
                    alpha.round().min(255.0) as u8,
                ]);
            }
        }
    }
    true
}
