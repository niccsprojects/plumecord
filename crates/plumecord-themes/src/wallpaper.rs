use std::borrow::Cow;
use std::cell::Cell;
use std::fs::{self, OpenOptions};
use std::io::{Cursor, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use phoenix_themes::Color;
use png::{BitDepth, ColorType, Compression, Limits, Transformations};
use sha2::{Digest, Sha256};
use thiserror::Error;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::anim::{self, ANIM_PIXELS, ANIM_SIDE, MAX_FRAMES, MAX_SHEET, SHEET_SIDE};
use crate::derive::Tones;
use crate::store::{
    Dirs, MAX_IMAGE, folder, image_path, is_sha, plain_file, read_plain, write_atomic,
};
use crate::theme::Fit;
use crate::video::fit;

pub const MAX_SIDE: u32 = 8192;
pub const MAX_PIXELS: u64 = 24_000_000;
pub const DRAW_SIDE: u32 = 2560;
pub const BUCKET: u32 = 256;
pub const MAX_CACHE: u64 = 256 << 20;
pub const MAX_SOURCE: usize = 48 << 20;
pub const BLURS: [u8; 6] = [0, 5, 10, 20, 30, 40];
pub const SOFT: &str = "Small picture, it looks soft at this size";
const SOFT_RATIO: u32 = 2;
const SHEET_GROWTH: u32 = 2;
const GLANCE: (u32, u32) = (320, 180);
const TONE_CELL: u32 = 16;
const TONE_SPARE: usize = 20;
const STILLS: &str = "s2";
const SHEETS: &str = "a3";
const MAX_DIM: u8 = 90;
const MAX_ENTRY: usize = 52 << 20;
const MAX_SCANS: usize = 32;

pub(crate) const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8\xff";
const GIF87: &[u8] = b"GIF87a";
const GIF89: &[u8] = b"GIF89a";
const STRIP: &[u8; 4] = b"plAN";
const STRIP_FORMAT: u8 = 2;
const WEIGHT: i32 = 1 << 12;
const IEND: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";
const SEAL: &[u8; 4] = b"plCK";
const SEAL_FORMAT: u8 = 1;
const SEAL_DATA: usize = 33;
const SEAL_LEN: usize = 12 + SEAL_DATA;
const STALE_TEMP: Duration = Duration::from_secs(3600);

thread_local! {
    static DECODES: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ImageError {
    #[error("The wallpaper is not a PNG, JPEG, GIF or WebP image")]
    Type,
    #[error("Pictures can be up to 48 MB and 24 megapixels, animated ones up to 12 MB")]
    TooLarge,
    #[error("The wallpaper is wider or taller than 8192 pixels")]
    TooWide,
    #[error("The wallpaper image is damaged")]
    Damaged,
    #[error("The wallpaper file is missing or can't be read")]
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub strip: Option<Strip>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strip {
    pub columns: u32,
    pub cell: (u32, u32),
    pub delays: Vec<u32>,
    pub plays: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Natural,
    Inside,
    Cover,
}

impl Reach {
    const fn suffix(self) -> &'static str {
        match self {
            Self::Natural => "",
            Self::Inside => "-i",
            Self::Cover => "-c",
        }
    }
}

impl From<Fit> for Reach {
    fn from(fit: Fit) -> Self {
        match fit {
            Fit::Center => Self::Natural,
            Fit::Contain => Self::Inside,
            Fit::Cover | Fit::Tile | Fit::Custom => Self::Cover,
        }
    }
}

impl Strip {
    #[must_use]
    pub fn origin(&self, frame: usize) -> (u32, u32) {
        let frame = u32::try_from(frame % self.delays.len().max(1)).unwrap_or(0);
        let columns = self.columns.max(1);
        (
            (frame % columns) * (self.cell.0 + 2) + 1,
            (frame / columns) * (self.cell.1 + 2) + 1,
        )
    }
}

struct Rgb {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[must_use]
pub fn decodes() -> u64 {
    DECODES.with(Cell::get)
}

#[must_use]
pub fn sniff(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(PNG) {
        Some(Kind::Png)
    } else if bytes.starts_with(JPEG) {
        Some(Kind::Jpeg)
    } else if bytes.starts_with(GIF87) || bytes.starts_with(GIF89) {
        Some(Kind::Gif)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(Kind::Webp)
    } else {
        None
    }
}

pub fn dimensions(bytes: &[u8]) -> Result<(u32, u32), ImageError> {
    let (width, height) = match sniff(bytes).ok_or(ImageError::Type)? {
        Kind::Png => png_header(bytes),
        Kind::Jpeg => jpeg_header(bytes),
        Kind::Gif => gif_header(bytes),
        Kind::Webp => webp_header(bytes),
    }
    .ok_or(ImageError::Damaged)?;
    if width == 0 || height == 0 {
        return Err(ImageError::Damaged);
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(ImageError::TooWide);
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    Ok((width, height))
}

#[must_use]
pub fn bucket(area: (u32, u32)) -> (u32, u32) {
    let (mut width, mut height) = (u64::from(area.0), u64::from(area.1));
    let draw = u64::from(DRAW_SIDE);
    let long = width.max(height);
    if long > draw {
        width = (width * draw).div_ceil(long);
        height = (height * draw).div_ceil(long);
    }
    let round = |side: u64| {
        let step = u64::from(BUCKET);
        let rounded = side.div_ceil(step).max(1) * step;
        u32::try_from(rounded.min(draw)).unwrap_or(DRAW_SIDE)
    };
    (round(width), round(height))
}

#[must_use]
pub fn aim(area: (u32, u32), blur: u8, reach: Reach) -> (u32, u32) {
    if step_blur(blur) > 0 || reach == Reach::Natural {
        return bucket(area);
    }
    (area.0.clamp(1, SHEET_SIDE), area.1.clamp(1, SHEET_SIDE))
}

#[must_use]
pub fn soft(image: (u32, u32), area: (u32, u32)) -> bool {
    let past =
        |image: u32, area: u32| u64::from(area) > u64::from(image.max(1)) * u64::from(SOFT_RATIO);
    past(image.0, area.0) || past(image.1, area.1)
}

pub fn prepare(bytes: &[u8], size: (u32, u32), dim: f32, blur: u8) -> Result<Prepared, ImageError> {
    let rgb = prepare_rgb(bytes, bucket(size), blur, Reach::Natural)?;
    let keep = u32::from(100 - percent(dim));
    let shade = |value: u8| u8::try_from((u32::from(value) * keep + 50) / 100).unwrap_or(u8::MAX);
    let pixels = rgb
        .pixels
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[red, green, blue]| [shade(red), shade(green), shade(blue), 255])
        .collect();
    Ok(Prepared {
        width: rgb.width,
        height: rgb.height,
        pixels,
    })
}

pub fn cached(
    sha: &str,
    size: (u32, u32),
    blur: u8,
    animate: bool,
    reach: Reach,
    dirs: &Dirs,
    live: &[PathBuf],
) -> Result<Entry, ImageError> {
    let original = image_path(sha, dirs).ok_or(ImageError::Missing)?;
    let size = aim(size, blur, reach);
    let blur = step_blur(blur);
    let dir = folder(&dirs.store())
        .and_then(|_| folder(&dirs.cache()))
        .map_err(|_| ImageError::Missing)?;
    let still = |suffix: &str| {
        dir.join(format!(
            "{sha}-{}x{}-b{blur:02}{suffix}{}-{STILLS}.png",
            size.0,
            size.1,
            reach.suffix()
        ))
    };
    let (moving, path) = if animate {
        (
            Some(dir.join(format!("{sha}-b{blur:02}-{SHEETS}.png"))),
            still("-f"),
        )
    } else {
        (None, still(""))
    };
    for known in moving.iter().chain([&path]) {
        if let Ok(entry) = read_entry(known) {
            touch(known);
            return Ok(entry);
        }
    }
    let bytes = read_plain(&original, MAX_IMAGE).map_err(|error| match error.kind() {
        ErrorKind::FileTooLarge => ImageError::TooLarge,
        _ => ImageError::Missing,
    })?;
    let sheet = moving.and_then(|moving| {
        [true, false].into_iter().find_map(|grow| {
            let (rgb, strip) = sheet(&bytes, blur, grow)?;
            let entry = seal(&rgb, Some(&strip)).ok()?;
            (entry.len() <= MAX_ENTRY).then(|| (moving.clone(), rgb, strip, entry))
        })
    });
    let (path, rgb, strip, entry) = if let Some((moving, rgb, strip, entry)) = sheet {
        (moving, rgb, Some(strip), entry)
    } else {
        let rgb = prepare_rgb(&bytes, size, blur, reach)?;
        let entry = seal(&rgb, None)?;
        (path, rgb, None, entry)
    };
    drop(bytes);
    write_atomic(&path, &entry).map_err(|_| ImageError::Missing)?;
    trim_dir(
        &dir,
        MAX_CACHE,
        &[live, std::slice::from_ref(&path)].concat(),
    );
    Ok(Entry {
        path,
        width: rgb.width,
        height: rgb.height,
        strip,
    })
}

fn read_entry(path: &Path) -> Result<Entry, ImageError> {
    let bytes = load(path)?;
    let (width, height) = dimensions(&bytes)?;
    Ok(Entry {
        path: path.to_owned(),
        width,
        height,
        strip: strip_of(&bytes),
    })
}

#[must_use]
pub fn animated(sha: &str, dirs: &Dirs) -> bool {
    image_path(sha, dirs)
        .and_then(|path| read_plain(&path, MAX_IMAGE).ok())
        .is_some_and(|bytes| moves(&bytes))
}

#[must_use]
pub fn size(sha: &str, dirs: &Dirs) -> Option<(u32, u32)> {
    let bytes = read_plain(&image_path(sha, dirs)?, MAX_IMAGE).ok()?;
    dimensions(&bytes).ok()
}

#[must_use]
pub fn tones(sha: &str, dirs: &Dirs, live: &[PathBuf]) -> Option<Tones> {
    let entry = cached(sha, GLANCE, 0, false, Reach::Natural, dirs, live).ok()?;
    let bytes = load(&entry.path).ok()?;
    let (pixels, channels) = decode_png(&bytes, entry.width, entry.height).ok()?;
    let cells = (
        entry.width.div_ceil(TONE_CELL),
        entry.height.div_ceil(TONE_CELL),
    );
    let small = shrink(&pixels, channels, (entry.width, entry.height), cells);
    let mut tones: Vec<Color> = small
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[r, g, b]| Color::rgb(r, g, b))
        .collect();
    tones.sort_by(|a, b| {
        let light = |color: &Color| color.contrast_ratio(Color::rgb(0, 0, 0));
        light(a).total_cmp(&light(b))
    });
    let spare = tones.len() / TONE_SPARE;
    Some(Tones {
        dark: *tones.get(spare)?,
        bright: *tones.get(tones.len().checked_sub(spare + 1)?)?,
    })
}

#[must_use]
pub fn moves(bytes: &[u8]) -> bool {
    sniff(bytes).is_some_and(|kind| timeline(bytes, kind).is_some())
}

fn timeline(bytes: &[u8], kind: Kind) -> Option<anim::Timeline> {
    catch_unwind(AssertUnwindSafe(|| anim::timeline(bytes, kind)))
        .ok()
        .flatten()
}

fn sheet(bytes: &[u8], blur: u8, grow: bool) -> Option<(Rgb, Strip)> {
    let kind = sniff(bytes)?;
    let (width, height) = dimensions(bytes).ok()?;
    if width > ANIM_SIDE || height > ANIM_SIDE || u64::from(width) * u64::from(height) > ANIM_PIXELS
    {
        return None;
    }
    let timeline = timeline(bytes, kind)?;
    if !anim::affordable(timeline.delays.len(), (width, height)) {
        return None;
    }
    DECODES.with(|count| count.set(count.get() + 1));
    let held = catch_unwind(AssertUnwindSafe(|| {
        anim::held(bytes, kind, (width, height), timeline.delays.len())
    }))
    .ok()?
    .ok()?;
    let plan = anim::plan(&anim::holds(&timeline.delays, &held))?;
    let reach = if grow { Reach::Inside } else { Reach::Natural };
    let side = DRAW_SIDE.min(width.max(height).saturating_mul(SHEET_GROWTH));
    let ideal = fitted((width, height), (side, side), reach, false);
    let grid = anim::grid(ideal, width.max(height), plan.keep.len())?;
    let radius = blur_radius(blur, ideal, grid.cell);
    let pixels = catch_unwind(AssertUnwindSafe(|| {
        anim::sheet(bytes, kind, (width, height), &plan, &grid, radius)
    }))
    .ok()?
    .ok()?;
    Some((
        Rgb {
            width: grid.sheet.0,
            height: grid.sheet.1,
            pixels,
        },
        Strip {
            columns: grid.columns,
            cell: grid.cell,
            delays: plan.delays,
            plays: timeline.plays,
        },
    ))
}

pub fn kept(bytes: Vec<u8>) -> Result<Vec<u8>, ImageError> {
    if bytes.len() <= MAX_IMAGE {
        return Ok(bytes);
    }
    let kind = sniff(&bytes).ok_or(ImageError::Type)?;
    let size = dimensions(&bytes)?;
    if bytes.len() > MAX_SOURCE || moves(&bytes) {
        return Err(ImageError::TooLarge);
    }
    let (pixels, channels) = decoded(&bytes, kind, size)?;
    drop(bytes);
    let rgb = shrink(&pixels, channels, size, size);
    drop(pixels);
    within(&rgb, size).ok_or(ImageError::Damaged)
}

pub(crate) fn within(rgb: &[u8], size: (u32, u32)) -> Option<Vec<u8>> {
    let mut longest = size.0.max(size.1);
    loop {
        let out = fit(size, longest);
        let pixels = if out == size {
            Cow::Borrowed(rgb)
        } else {
            Cow::Owned(shrink(rgb, 3, size, out))
        };
        let png = rgb_png(&pixels, out, Compression::Balanced)?;
        if png.len() <= MAX_IMAGE {
            return Some(png);
        }
        longest = longest * 7 / 8;
    }
}

pub fn load(path: &Path) -> Result<Vec<u8>, ImageError> {
    let bytes = read_plain(path, MAX_ENTRY).map_err(|error| match error.kind() {
        ErrorKind::NotFound => ImageError::Missing,
        _ => ImageError::Damaged,
    })?;
    if sealed(&bytes) {
        Ok(bytes)
    } else {
        Err(ImageError::Damaged)
    }
}

pub fn trim(dirs: &Dirs, cap: u64, live: &[PathBuf]) {
    trim_dir(&dirs.cache(), cap, live);
}

#[must_use]
pub fn step_blur(blur: u8) -> u8 {
    BLURS
        .iter()
        .copied()
        .min_by_key(|step| (step.abs_diff(blur), *step))
        .unwrap_or(0)
}

fn percent(dim: f32) -> u8 {
    let scaled = (dim * 100.0).round();
    (0..=MAX_DIM)
        .rev()
        .find(|step| scaled >= f32::from(*step))
        .unwrap_or(0)
}

fn prepare_rgb(
    bytes: &[u8],
    target: (u32, u32),
    blur: u8,
    reach: Reach,
) -> Result<Rgb, ImageError> {
    if bytes.len() > MAX_IMAGE {
        return Err(ImageError::TooLarge);
    }
    let kind = sniff(bytes).ok_or(ImageError::Type)?;
    let (width, height) = dimensions(bytes)?;
    let sharp = blur == 0 && reach != Reach::Natural;
    let (out_w, out_h) = fitted((width, height), target, reach, sharp);
    let (pixels, channels) = decoded(bytes, kind, (width, height))?;
    let mut rgb = resized(&pixels, channels, (width, height), (out_w, out_h));
    drop(pixels);
    let radius = blur_radius(blur, target, (out_w, out_h));
    box_blur(&mut rgb, out_w as usize, out_h as usize, radius);
    Ok(Rgb {
        width: out_w,
        height: out_h,
        pixels: rgb,
    })
}

fn decoded(
    bytes: &[u8],
    kind: Kind,
    (width, height): (u32, u32),
) -> Result<(Vec<u8>, usize), ImageError> {
    DECODES.with(|count| count.set(count.get() + 1));
    catch_unwind(AssertUnwindSafe(|| match kind {
        Kind::Png => decode_png(bytes, width, height),
        Kind::Jpeg => decode_jpeg(bytes, width, height),
        Kind::Gif | Kind::Webp => anim::first(bytes, kind, (width, height)),
    }))
    .map_err(|_| ImageError::Damaged)?
}

pub(crate) fn png_header(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(8..16)? != b"\0\0\0\x0dIHDR" {
        return None;
    }
    Some((be32(bytes.get(16..20)?), be32(bytes.get(20..24)?)))
}

fn jpeg_header(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        while *bytes.get(at)? == 0xff {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        match marker {
            0x01 | 0xd0..=0xd7 => continue,
            0xd8 | 0xd9 | 0xda | 0x00 => return None,
            _ => {}
        }
        let length = usize::from(be16(bytes.get(at..at + 2)?));
        if length < 2 {
            return None;
        }
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let frame = bytes.get(at + 2..at + length)?;
            let height = be16(frame.get(1..3)?);
            let width = be16(frame.get(3..5)?);
            return Some((u32::from(width), u32::from(height)));
        }
        at += length;
    }
}

fn gif_header(bytes: &[u8]) -> Option<(u32, u32)> {
    let size = bytes.get(6..10)?;
    Some((
        u32::from(u16::from_le_bytes([size[0], size[1]])),
        u32::from(u16::from_le_bytes([size[2], size[3]])),
    ))
}

fn webp_header(bytes: &[u8]) -> Option<(u32, u32)> {
    let le24 = |at: usize| {
        bytes
            .get(at..at + 3)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]))
    };
    match bytes.get(12..16)? {
        b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
        b"VP8L" => {
            if *bytes.get(20)? != 0x2f {
                return None;
            }
            let b = bytes.get(21..25)?;
            let bits = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        b"VP8 " => {
            if bytes.get(23..26)? != b"\x9d\x01\x2a" {
                return None;
            }
            let b = bytes.get(26..30)?;
            Some((
                u32::from(u16::from_le_bytes([b[0], b[1]]) & 0x3fff),
                u32::from(u16::from_le_bytes([b[2], b[3]]) & 0x3fff),
            ))
        }
        _ => None,
    }
}

pub(crate) const fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

pub(crate) const fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn decode_png(bytes: &[u8], width: u32, height: u32) -> Result<(Vec<u8>, usize), ImageError> {
    let frame_cap = usize::try_from(u64::from(width) * u64::from(height) * 4)
        .map_err(|_| ImageError::TooLarge)?;
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), Limits { bytes: frame_cap });
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| ImageError::Damaged)?;
    if reader.info().size() != (width, height) {
        return Err(ImageError::Damaged);
    }
    let size = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
    if size > frame_cap {
        return Err(ImageError::TooLarge);
    }
    let mut pixels = vec![0; size];
    let out = reader
        .next_frame(&mut pixels)
        .map_err(|_| ImageError::Damaged)?;
    let channels = out.color_type.samples();
    if (out.width, out.height) != (width, height)
        || out.bit_depth != BitDepth::Eight
        || out.line_size != width as usize * channels
    {
        return Err(ImageError::Damaged);
    }
    pixels.truncate(out.line_size * height as usize);
    Ok((pixels, channels))
}

fn decode_jpeg(bytes: &[u8], width: u32, height: u32) -> Result<(Vec<u8>, usize), ImageError> {
    let options = DecoderOptions::default()
        .set_use_unsafe(false)
        .set_strict_mode(true)
        .set_max_width(width as usize)
        .set_max_height(height as usize)
        .jpeg_set_max_scans(MAX_SCANS)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|_| ImageError::Damaged)?;
    if decoder.dimensions() != Some((width as usize, height as usize)) {
        return Err(ImageError::Damaged);
    }
    let expected = width as usize * height as usize * 3;
    if decoder.output_buffer_size() != Some(expected) {
        return Err(ImageError::Damaged);
    }
    let pixels = decoder.decode().map_err(|_| ImageError::Damaged)?;
    if pixels.len() != expected {
        return Err(ImageError::Damaged);
    }
    Ok((pixels, 3))
}

fn fitted(image: (u32, u32), target: (u32, u32), reach: Reach, sharp: bool) -> (u32, u32) {
    let (w, h) = (u64::from(image.0), u64::from(image.1));
    let (bw, bh) = (u64::from(target.0), u64::from(target.1));
    let across = (bw, (h * bw).div_ceil(w));
    let down = ((w * bh).div_ceil(h), bh);
    let wide = bw * h >= bh * w;
    let (cover, inside) = if wide { (across, down) } else { (down, across) };
    let grows = |size: (u64, u64)| size.0 > w || size.1 > h;
    let (mut out_w, mut out_h) = match reach {
        Reach::Inside if sharp => inside,
        _ if !grows(cover) => cover,
        Reach::Cover => cover,
        Reach::Inside if grows(inside) => inside,
        Reach::Inside | Reach::Natural => (w, h),
    };
    let draw = u64::from(DRAW_SIDE);
    let growth = u64::from(SOFT_RATIO);
    let longest = match sharp {
        true if out_w <= w * growth && out_h <= h * growth => u64::from(SHEET_SIDE),
        true => draw.max(w.max(h)).min(u64::from(SHEET_SIDE)),
        false => draw,
    };
    if out_w.max(out_h) > longest {
        if out_w >= out_h {
            (out_w, out_h) = (longest, (out_h * longest / out_w).max(1));
        } else {
            (out_w, out_h) = ((out_w * longest / out_h).max(1), longest);
        }
    }
    let most = MAX_SHEET / 4;
    if out_w * out_h > most {
        let across = (most * out_w / out_h).isqrt().max(1);
        (out_w, out_h) = (across, (across * out_h / out_w).max(1));
    }
    let side = |value: u64| u32::try_from(value).unwrap_or(DRAW_SIDE);
    (side(out_w), side(out_h))
}

fn blur_radius(blur: u8, target: (u32, u32), out: (u32, u32)) -> usize {
    let blur = u64::from(blur);
    let along = |out: u32, target: u32| {
        (blur * u64::from(out) + u64::from(target) / 2) / u64::from(target.max(1))
    };
    let radius = along(out.0, target.0).min(along(out.1, target.1)).min(blur);
    usize::try_from(radius).unwrap_or(0)
}

pub(crate) fn resized(src: &[u8], channels: usize, image: (u32, u32), out: (u32, u32)) -> Vec<u8> {
    let small = (out.0.min(image.0), out.1.min(image.1));
    let rgb = shrink(src, channels, image, small);
    if small == out {
        rgb
    } else {
        enlarge(&rgb, small, out)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::manual_midpoint,
    clippy::suboptimal_flops
)]
fn taps(from: usize, to: usize) -> Vec<([usize; 4], [i32; 4])> {
    let last = from - 1;
    (0..to)
        .map(|at| {
            let center = (at as f64 + 0.5) * from as f64 / to as f64 - 0.5;
            let base = center.floor();
            let t = center - base;
            let curve = [
                ((2.0 - t) * t - 1.0) * t / 2.0,
                ((3.0 * t - 5.0) * t * t + 2.0) / 2.0,
                ((4.0 - 3.0 * t) * t + 1.0) * t / 2.0,
                (t - 1.0) * t * t / 2.0,
            ];
            let mut weights = curve.map(|weight| (weight * f64::from(WEIGHT)).round() as i32);
            weights[1] += WEIGHT - weights.iter().sum::<i32>();
            let base = base as i64;
            let index = [-1, 0, 1, 2].map(|step| (base + step).clamp(0, last as i64) as usize);
            (index, weights)
        })
        .collect()
}

#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn enlarge(src: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let (fw, fh) = (from.0 as usize, from.1 as usize);
    let (tw, th) = (to.0 as usize, to.1 as usize);
    if fw == 0 || fh == 0 || src.len() < fw * fh * 3 {
        return vec![0; tw * th * 3];
    }
    let across = taps(fw, tw);
    let mut wide = vec![0_i16; tw * fh * 3];
    for (line, out) in src.chunks_exact(fw * 3).zip(wide.chunks_exact_mut(tw * 3)) {
        for ((index, weights), px) in across.iter().zip(out.as_chunks_mut::<3>().0) {
            for (c, value) in px.iter_mut().enumerate() {
                let sum: i32 = index
                    .iter()
                    .zip(weights)
                    .map(|(at, weight)| i32::from(line[at * 3 + c]) * weight)
                    .sum();
                *value = ((sum + 128) >> 8) as i16;
            }
        }
    }
    let mut pixels = Vec::with_capacity(tw * th * 3);
    for (index, weights) in taps(fh, th) {
        let rows = index.map(|row| &wide[row * tw * 3..(row + 1) * tw * 3]);
        for at in 0..tw * 3 {
            let sum: i32 = rows
                .iter()
                .zip(&weights)
                .map(|(row, weight)| i32::from(row[at]) * weight)
                .sum();
            pixels.push(((sum + (1 << 15)) >> 16).clamp(0, 255) as u8);
        }
    }
    pixels
}

fn shares(from: usize, to: usize) -> Vec<(usize, u64, u64)> {
    (0..from)
        .map(|at| {
            let (start, end) = (at * to, (at + 1) * to);
            let first = start / from;
            let edge = ((first + 1) * from).min(end);
            (first, (edge - start) as u64, (end - edge) as u64)
        })
        .collect()
}

#[must_use]
pub fn shrink(src: &[u8], channels: usize, image: (u32, u32), out: (u32, u32)) -> Vec<u8> {
    let (width, height) = (image.0 as usize, image.1 as usize);
    let (out_w, out_h) = (out.0 as usize, out.1 as usize);
    let across = shares(width, out_w);
    let whole = (width as u64) * (height as u64) * 255;
    let mut row = vec![0_u64; out_w * 3];
    let mut sums = vec![0_u64; out_w * 3];
    let mut pixels = Vec::with_capacity(out_w * out_h * 3);
    let mut filled = 0;
    let lines = src
        .chunks_exact(width * channels)
        .zip(shares(height, out_h));
    for (line, (_, here, next)) in lines {
        row.fill(0);
        for (px, &(target, own, over)) in line.chunks_exact(channels).zip(&across) {
            let (rgb, alpha) = match *px {
                [g] => ([g, g, g], 255),
                [g, a] => ([g, g, g], a),
                [r, g, b] => ([r, g, b], 255),
                [r, g, b, a] => ([r, g, b], a),
                _ => ([0; 3], 0),
            };
            for (c, value) in rgb.into_iter().enumerate() {
                let value = u64::from(value) * u64::from(alpha);
                row[target * 3 + c] += value * own;
                if over > 0 {
                    row[target * 3 + 3 + c] += value * over;
                }
            }
        }
        for (sum, value) in sums.iter_mut().zip(&row) {
            *sum += value * here;
        }
        filled += here;
        if filled == height as u64 {
            for (sum, value) in sums.iter_mut().zip(&row) {
                pixels.push(u8::try_from((*sum + whole / 2) / whole).unwrap_or(u8::MAX));
                *sum = value * next;
            }
            filled = next;
        }
    }
    pixels
}

pub(crate) fn box_blur(pixels: &mut [u8], width: usize, height: usize, radius: usize) {
    if radius == 0 {
        return;
    }
    let mut line = Vec::new();
    for _ in 0..3 {
        for y in 0..height {
            blur_line(pixels, &mut line, y * width * 3, 3, width, radius);
        }
        for x in 0..width {
            blur_line(pixels, &mut line, x * 3, width * 3, height, radius);
        }
    }
}

fn blur_line(
    pixels: &mut [u8],
    line: &mut Vec<[u32; 3]>,
    start: usize,
    step: usize,
    len: usize,
    radius: usize,
) {
    line.clear();
    line.extend((0..len).map(|i| {
        let at = start + i * step;
        [
            u32::from(pixels[at]),
            u32::from(pixels[at + 1]),
            u32::from(pixels[at + 2]),
        ]
    }));
    let last = len - 1;
    let width = u32::try_from(radius * 2 + 1).unwrap_or(u32::MAX);
    let mut sum = [0_u32; 3];
    for k in 0..=radius * 2 {
        let px = line[k.saturating_sub(radius).min(last)];
        for c in 0..3 {
            sum[c] += px[c];
        }
    }
    for i in 0..len {
        let at = start + i * step;
        for c in 0..3 {
            pixels[at + c] = u8::try_from((sum[c] + width / 2) / width).unwrap_or(u8::MAX);
        }
        let add = line[(i + radius + 1).min(last)];
        let remove = line[i.saturating_sub(radius)];
        for c in 0..3 {
            sum[c] = sum[c] + add[c] - remove[c];
        }
    }
}

fn chunk(bytes: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) -> Result<(), ImageError> {
    let len = u32::try_from(data.len()).map_err(|_| ImageError::TooLarge)?;
    let mut crc = crc32fast::Hasher::new();
    crc.update(&kind);
    crc.update(data);
    bytes.extend_from_slice(&len.to_be_bytes());
    bytes.extend_from_slice(&kind);
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(&crc.finalize().to_be_bytes());
    Ok(())
}

fn strip_data(strip: &Strip) -> Option<Vec<u8>> {
    let narrow = |value: u32| u16::try_from(value).ok().map(u16::to_be_bytes);
    let mut data = vec![STRIP_FORMAT];
    data.extend(narrow(strip.columns)?);
    data.extend(narrow(strip.cell.0)?);
    data.extend(narrow(strip.cell.1)?);
    data.extend(u16::try_from(strip.delays.len()).ok()?.to_be_bytes());
    data.extend(strip.plays.to_be_bytes());
    data.extend(strip.delays.iter().flat_map(|delay| delay.to_be_bytes()));
    Some(data)
}

fn strip_of(bytes: &[u8]) -> Option<Strip> {
    let (sheet_w, sheet_h) = png_header(bytes)?;
    let mut at = PNG.len();
    let data = loop {
        let head = bytes.get(at..at + 8)?;
        let len = usize::try_from(be32(&head[..4])).ok()?;
        if &head[4..8] == STRIP {
            break bytes.get(at + 8..at + 8 + len)?;
        }
        if &head[4..8] == b"IEND" {
            return None;
        }
        at = at.checked_add(12)?.checked_add(len)?;
    };
    let [
        format,
        c0,
        c1,
        w0,
        w1,
        h0,
        h1,
        n0,
        n1,
        p0,
        p1,
        p2,
        p3,
        rest @ ..,
    ] = data
    else {
        return None;
    };
    let count = usize::from(u16::from_be_bytes([*n0, *n1]));
    if *format != STRIP_FORMAT || rest.len() != count * 4 {
        return None;
    }
    let strip = Strip {
        columns: u32::from(u16::from_be_bytes([*c0, *c1])),
        cell: (
            u32::from(u16::from_be_bytes([*w0, *w1])),
            u32::from(u16::from_be_bytes([*h0, *h1])),
        ),
        delays: rest
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_be_bytes(*word))
            .collect(),
        plays: u32::from_be_bytes([*p0, *p1, *p2, *p3]),
    };
    let rows = u32::try_from(count).ok()?.div_ceil(strip.columns.max(1));
    let fits = strip.columns > 0
        && strip.cell.0 > 0
        && strip.cell.1 > 0
        && u64::from(strip.columns) * u64::from(strip.cell.0 + 2) <= u64::from(sheet_w)
        && u64::from(rows) * u64::from(strip.cell.1 + 2) <= u64::from(sheet_h);
    (fits && (2..=MAX_FRAMES).contains(&count)).then_some(strip)
}

pub(crate) fn rgb_png(
    pixels: &[u8],
    (width, height): (u32, u32),
    compression: Compression,
) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(ColorType::Rgb);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_compression(compression);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(pixels).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

fn tail(body: &[u8]) -> Result<Vec<u8>, ImageError> {
    let mut data = vec![SEAL_FORMAT];
    data.extend_from_slice(&Sha256::digest(body));
    let mut tail = Vec::with_capacity(SEAL_LEN + IEND.len());
    chunk(&mut tail, *SEAL, &data)?;
    tail.extend_from_slice(IEND);
    Ok(tail)
}

fn seal(rgb: &Rgb, strip: Option<&Strip>) -> Result<Vec<u8>, ImageError> {
    let mut bytes = rgb_png(&rgb.pixels, (rgb.width, rgb.height), Compression::Fast)
        .ok_or(ImageError::Damaged)?;
    if !bytes.ends_with(IEND) {
        return Err(ImageError::Damaged);
    }
    bytes.truncate(bytes.len() - IEND.len());
    if let Some(strip) = strip {
        chunk(
            &mut bytes,
            *STRIP,
            &strip_data(strip).ok_or(ImageError::TooLarge)?,
        )?;
    }
    let tail = tail(&bytes)?;
    bytes.extend(tail);
    Ok(bytes)
}

fn sealed(bytes: &[u8]) -> bool {
    let Some(body_len) = bytes.len().checked_sub(SEAL_LEN + IEND.len()) else {
        return false;
    };
    let (body, end) = bytes.split_at(body_len);
    tail(body).is_ok_and(|tail| tail == end)
        && sniff(body) == Some(Kind::Png)
        && png_header(body).is_some_and(|(w, h)| {
            (1..=SHEET_SIDE).contains(&w)
                && (1..=SHEET_SIDE).contains(&h)
                && u64::from(w) * u64::from(h) * 4 <= MAX_SHEET
        })
}

fn touch(path: &Path) {
    if let Ok(file) = OpenOptions::new().append(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn entry_name(name: &str) -> bool {
    name.len() > 69
        && name.is_char_boundary(64)
        && is_sha(&name[..64])
        && name.as_bytes()[64] == b'-'
        && has_extension(name, "png")
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|ext| ext == extension)
}

fn trim_dir(dir: &Path, cap: u64, keep: &[PathBuf]) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut entries = Vec::new();
    for item in read.flatten() {
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let path = item.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !plain_file(&meta) {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if name.starts_with('.') && has_extension(&name, "tmp") {
            if now
                .duration_since(modified)
                .is_ok_and(|age| age > STALE_TEMP)
            {
                let _ = fs::remove_file(&path);
            }
        } else if entry_name(&name) {
            let kept = keep.contains(&path);
            entries.push((kept, modified, meta.len(), path));
        }
    }
    let mut total: u64 = entries.iter().map(|entry| entry.2).sum();
    entries.sort_by_key(|entry| (entry.0, entry.1));
    for (kept, _, len, path) in entries {
        if total <= cap || kept {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SHEET, Reach, SHEET_SIDE, aim, fitted};

    fn drawn(image: (u32, u32), window: (u32, u32), reach: Reach) -> (u32, u32) {
        fitted(image, aim(window, 0, reach), reach, true)
    }

    #[test]
    fn a_still_matches_the_windows_real_pixels() {
        for (image, window, size) in [
            ((1920, 1080), (1920, 1080), (1920, 1080)),
            ((2560, 1440), (2560, 1440), (2560, 1440)),
            ((3840, 2160), (2560, 1440), (2560, 1440)),
            ((3840, 2160), (5120, 1440), (5120, 2880)),
            ((5120, 1440), (5120, 1440), (5120, 1440)),
            ((3840, 2160), (1707, 1001), (1780, 1001)),
            ((400, 300), (1920, 1080), (1920, 1440)),
            ((400, 300), (1200, 700), (1200, 900)),
            ((400, 300), (5120, 1440), (2560, 1920)),
        ] {
            assert_eq!(
                drawn(image, window, Reach::Cover),
                size,
                "{image:?} in {window:?}"
            );
        }
        for (image, size) in [
            ((3840, 2160), (2560, 1440)),
            ((7680, 1000), (5120, 667)),
            ((1000, 1000), (1440, 1440)),
        ] {
            assert_eq!(drawn(image, (5120, 1440), Reach::Inside), size, "{image:?}");
        }
    }

    #[test]
    fn no_still_outgrows_a_texture() {
        for image in [
            (3000, 6000),
            (8192, 2900),
            (2900, 8192),
            (4896, 4896),
            (90, 8192),
        ] {
            for window in [(5120, 1440), (7680, 4320), (1440, 5120), (1, 1)] {
                let (width, height) = drawn(image, window, Reach::Cover);
                assert!(width >= 1 && height >= 1);
                assert!(width.max(height) <= SHEET_SIDE, "{image:?} {window:?}");
                assert!(u64::from(width) * u64::from(height) * 4 <= MAX_SHEET);
            }
        }
    }
}
