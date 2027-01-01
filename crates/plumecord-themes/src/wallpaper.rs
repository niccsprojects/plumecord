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
use crate::player::MOST_BLUR;
use crate::store::{
    Dirs, MAX_IMAGE, folder, hex, image_path, is_sha, plain_file, read_plain, write_atomic,
};
use crate::theme::Fit;
use crate::video::fit;

pub const MAX_SIDE: u32 = 8192;
pub const MAX_PIXELS: u64 = 24_000_000;
pub const DRAW_SIDE: u32 = 2560;
pub const BUCKET: u32 = 256;
pub const MAX_CACHE: u64 = 256 << 20;
pub const MAX_SOURCE: usize = 48 << 20;
pub const BLURS: [u8; 9] = [0, 5, 10, 15, 20, 25, 30, 35, 40];
pub const SOFT: &str = "Small picture, it looks soft at this size";
const SOFT_RATIO: u32 = 2;
const COVER_SIDE: u32 = 4096;
const COVER_CELLS: u32 = 14;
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
        let area = if blur == 0 {
            String::new()
        } else {
            format!("-{}x{}", size.0, size.1)
        };
        (
            Some(dir.join(format!("{sha}{area}-b{blur:02}-{SHEETS}.png"))),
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
            let (rgb, strip) = sheet(&bytes, blur, size, grow)?;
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

pub fn small(
    bytes: &[u8],
    size: (u32, u32),
    dirs: &Dirs,
    live: &[PathBuf],
) -> Result<Entry, ImageError> {
    let dir = folder(&dirs.store())
        .and_then(|_| folder(&dirs.cache()))
        .map_err(|_| ImageError::Missing)?;
    let sha = hex(&Sha256::digest(bytes));
    let path = dir.join(format!("{sha}-{}x{}-b00-{STILLS}.png", size.0, size.1));
    if let Ok(entry) = read_entry(&path) {
        touch(&path);
        return Ok(entry);
    }
    let rgb = prepare_rgb(bytes, size, 0, Reach::Natural)?;
    write_atomic(&path, &seal(&rgb, None)?).map_err(|_| ImageError::Missing)?;
    trim_dir(
        &dir,
        MAX_CACHE,
        &[live, std::slice::from_ref(&path)].concat(),
    );
    Ok(Entry {
        path,
        width: rgb.width,
        height: rgb.height,
        strip: None,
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

#[must_use]
pub fn frames(bytes: &[u8], kind: Kind) -> Option<usize> {
    timeline(bytes, kind).map(|timeline| timeline.delays.len())
}

fn timeline(bytes: &[u8], kind: Kind) -> Option<anim::Timeline> {
    catch_unwind(AssertUnwindSafe(|| anim::timeline(bytes, kind)))
        .ok()
        .flatten()
}

fn sheet(bytes: &[u8], blur: u8, area: (u32, u32), grow: bool) -> Option<(Rgb, Strip)> {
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
    let radius = blur_radius(blur, area, grid.cell);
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

pub struct Cover {
    pub png: Vec<u8>,
    pub tint: [u8; 3],
    pub vivid: [u8; 3],
}

struct Square {
    pixels: Vec<u8>,
    channels: usize,
    edge: u32,
}

impl Square {
    fn shrunk(&self, side: u32) -> (Vec<u8>, u32) {
        let out = side.clamp(1, self.edge);
        let whole = (self.edge, self.edge);
        (shrink(&self.pixels, self.channels, whole, (out, out)), out)
    }
}

fn square(bytes: &[u8]) -> Result<Square, ImageError> {
    let (width, height) = dimensions(bytes)?;
    if width.max(height) > COVER_SIDE {
        return Err(ImageError::TooLarge);
    }
    middle(bytes)
}

fn middle(bytes: &[u8]) -> Result<Square, ImageError> {
    let kind = sniff(bytes).ok_or(ImageError::Type)?;
    let (width, height) = dimensions(bytes)?;
    let (pixels, channels) = decoded(bytes, kind, (width, height))?;
    let edge = width.min(height);
    let line = width as usize * channels;
    let left = ((width - edge) / 2) as usize * channels;
    let pixels = pixels
        .chunks_exact(line)
        .skip(((height - edge) / 2) as usize)
        .take(edge as usize)
        .flat_map(|row| &row[left..left + edge as usize * channels])
        .copied()
        .collect();
    Ok(Square {
        pixels,
        channels,
        edge,
    })
}

pub(crate) fn small_square(bytes: &[u8], side: u32) -> Result<Vec<u8>, ImageError> {
    Ok(square(bytes)?.shrunk(side).0)
}

/// # Errors
/// When the picture can't be read or is larger than a cover should be.
pub fn cover_pixels(bytes: &[u8], side: u32) -> Result<(Vec<u8>, u32), ImageError> {
    let (rgb, side) = square(bytes)?.shrunk(side);
    let bgra = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|[red, green, blue]| [*blue, *green, *red, u8::MAX])
        .collect();
    Ok((bgra, side))
}

fn softened(from: &[[f32; 3]], side: usize) -> Vec<[f32; 3]> {
    const REACH: usize = 4;
    let last = side - 1;
    let mut out = Vec::with_capacity(from.len());
    for y in 0..side {
        let row = &from[y * side..][..side];
        for x in 0..side {
            let mut sum = [0.0; 3];
            for at in 0..=2 * REACH {
                let pixel = row[(x + at).saturating_sub(REACH).min(last)];
                sum = [0, 1, 2].map(|part| sum[part] + pixel[part]);
            }
            #[expect(clippy::cast_precision_loss, reason = "nine pixels")]
            out.push(sum.map(|part| part / (2 * REACH + 1) as f32));
        }
    }
    (0..side * side)
        .map(|at| out[at % side * side + at / side])
        .collect()
}

/// # Errors
/// When the picture can't be read or is larger than a cover should be.
pub fn backdrop(bytes: &[u8]) -> Result<(Vec<u8>, u32), ImageError> {
    const SIDE: u32 = 48;
    const PASSES: u8 = 3;
    const RICHER: f32 = 1.3;
    const DARK: f32 = 0.1;
    const DARKEST: f32 = 0.0517;
    const LEAST_DARK: f32 = 0.401;
    const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let (rgb, side) = square(bytes)?.shrunk(SIDE);
    let mut pixels = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|pixel| pixel.map(|part| (f32::from(part) / 255.0).powf(2.2)))
        .collect::<Vec<_>>();
    let light = |pixel: &[f32; 3]| {
        let parts = pixel.iter().zip(LUMA);
        parts.map(|(part, share)| part * share).sum::<f32>()
    };
    let mut lights = pixels.iter().map(light).collect::<Vec<_>>();
    lights.sort_by(f32::total_cmp);
    let strong = lights[lights.len() * 86 / 100].max(1.0e-4);
    let darker = (DARK / strong).clamp(DARKEST, LEAST_DARK);
    for _ in 0..2 * PASSES {
        pixels = softened(&pixels, side as usize);
    }
    for pixel in &mut pixels {
        let gray = light(pixel);
        *pixel = pixel.map(|part| (part - gray).mul_add(RICHER, gray).max(0.0));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "held between 0 and 255"
    )]
    let byte = |part: f32| ((part * darker).min(1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    let bgra = pixels
        .iter()
        .flat_map(|[red, green, blue]| [byte(*blue), byte(*green), byte(*red), u8::MAX])
        .collect();
    Ok((bgra, side))
}

/// # Errors
/// When the picture can't be read or is larger than a cover should be.
pub fn cover(bytes: &[u8], side: u32) -> Result<Cover, ImageError> {
    let square = square(bytes)?;
    let (small, out) = square.shrunk(side);
    let png = rgb_png(&small, (out, out), Compression::Fast).ok_or(ImageError::Damaged)?;
    let (tint, vivid) = colors(&square.shrunk(COVER_CELLS).0);
    Ok(Cover { png, tint, vivid })
}

pub fn icon(bytes: &[u8], side: u32) -> Result<Vec<u8>, ImageError> {
    let square = middle(bytes)?;
    let (rgb, out) = square.shrunk(side);
    if square.channels.is_multiple_of(2) {
        let whole = (square.edge, square.edge);
        let clear = square
            .pixels
            .chunks_exact(square.channels)
            .filter_map(|pixel| pixel.last().copied())
            .collect::<Vec<_>>();
        let clear = shrink(&clear, 1, whole, (out, out));
        let rgba = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(clear.as_chunks::<3>().0)
            .flat_map(|(color, &[alpha, ..])| {
                let [red, green, blue] = color.map(|part| match alpha {
                    0 => 0,
                    _ => u8::try_from(u32::from(part) * 255 / u32::from(alpha)).unwrap_or(u8::MAX),
                });
                [red, green, blue, alpha]
            })
            .collect::<Vec<_>>();
        return encoded(&rgba, (out, out), ColorType::Rgba, Compression::Fast)
            .ok_or(ImageError::Damaged);
    }
    rgb_png(&rgb, (out, out), Compression::Fast).ok_or(ImageError::Damaged)
}

fn colors(rgb: &[u8]) -> ([u8; 3], [u8; 3]) {
    const PLAIN: [u8; 3] = [150, 150, 160];
    const RICHER: f32 = 1.5;
    const LIGHTER: f32 = 30.0;
    let (mut vivid, mut best) = (PLAIN, 0.0);
    let (mut sum, mut weight) = ([0.0; 3], 0.0);
    for pixel in rgb.as_chunks::<3>().0 {
        let [high, low] = [pixel.iter().max(), pixel.iter().min()]
            .map(|side| f32::from(side.copied().unwrap_or_default()) / 255.0);
        let color = high - low;
        if color * (0.35 + high) > best {
            best = color * (0.35 + high);
            vivid = *pixel;
        }
        let share = 0.05 + color;
        for (sum, part) in sum.iter_mut().zip(pixel) {
            *sum = f32::from(*part).mul_add(share, *sum);
        }
        weight += share;
    }
    let average = sum.map(|part| part / f32::max(weight, f32::EPSILON));
    let middle = f32::midpoint(
        average.iter().copied().fold(f32::MIN, f32::max),
        average.iter().copied().fold(f32::MAX, f32::min),
    );
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "held between 0 and 255"
    )]
    let tint = average.map(|part| {
        (part - middle)
            .mul_add(RICHER, middle + LIGHTER)
            .round()
            .clamp(0.0, 255.0) as u8
    });
    (tint, vivid)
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

pub(crate) fn decode_png(
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, usize), ImageError> {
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

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a share of a picture's height"
)]
pub fn softness(blur: u8, target: (u32, u32), out: (u32, u32)) -> u32 {
    let radius = blur_radius(step_blur(blur), target, out) as f64;
    let spread = (radius * (radius + 1.0)).sqrt() / f64::from(out.1.max(1));
    ((spread * 100_000.0).round() as u32).min(MOST_BLUR)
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

#[must_use]
pub fn picture_png(rgb: &[u8], size: (u32, u32)) -> Option<Vec<u8>> {
    rgb_png(rgb, size, Compression::Balanced)
}

pub(crate) fn rgb_png(
    pixels: &[u8],
    size: (u32, u32),
    compression: Compression,
) -> Option<Vec<u8>> {
    encoded(pixels, size, ColorType::Rgb, compression)
}

fn encoded(
    pixels: &[u8],
    (width, height): (u32, u32),
    color: ColorType,
    compression: Compression,
) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(color);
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
