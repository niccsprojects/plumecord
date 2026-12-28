use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::store::{in_cloud, open_plain};
use crate::wallpaper::within;

pub const STILL_ARG: &str = "--video-still";
pub const EXTENSIONS: [&str; 3] = ["mp4", "m4v", "webm"];
pub const MAX_VIDEO: u64 = 2 << 30;
pub const MAX_VIDEO_SIDE: u32 = 4096;
pub const MAX_VIDEO_PIXELS: u64 = 4096 * 2304;
pub const TIMEOUT: Duration = Duration::from_secs(20);
pub const DARK: u8 = 24;
pub const SHARES: [u64; 5] = [10, 25, 40, 55, 70];
const MAX_BOXES: usize = 256;
const POLL: Duration = Duration::from_millis(20);
const BRANDS: [&[u8; 4]; 13] = [
    b"isom", b"iso2", b"iso3", b"iso4", b"iso5", b"iso6", b"mp41", b"mp42", b"avc1", b"M4V ",
    b"dash", b"mmp4", b"MSNV",
];
const EBML: u64 = 0x1A45_DFA3;
const DOC_TYPE: u64 = 0x4282;
const SEGMENT: u64 = 0x1853_8067;
const CLUSTER: u64 = 0x1F43_B675;
const TRACKS: u64 = 0x1654_AE6B;
const TRACK_ENTRY: u64 = 0xAE;
const VIDEO: u64 = 0xE0;
const PIXEL_WIDTH: u64 = 0xB0;
const PIXEL_HEIGHT: u64 = 0xBA;
const MAX_ELEMENT: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum VideoError {
    #[error("The video isn't an MP4 or WebM file")]
    Type,
    #[error("The video is larger than 2 GB")]
    TooLarge,
    #[error("The video is larger than 4096 x 2304")]
    TooWide,
    #[error("The video uses a format other than H.264, HEVC, VP9 or AV1")]
    Codec,
    #[error("The video file is missing or can't be read")]
    Missing,
    #[error("Taking a still from the video took too long")]
    Timeout,
    #[error("Couldn't take a still from the video")]
    Failed,
    #[error("Windows needs the HEVC Video Extensions from the Microsoft Store for this video")]
    Hevc,
    #[error("Windows needs the AV1 Video Extension from the Microsoft Store for this video")]
    Av1,
    #[error(
        "This Windows has no media features. Add the Media Feature Pack under Optional features in Windows Settings"
    )]
    NoMedia,
    #[error("The video is only in the cloud. Download it to this PC first")]
    InCloud,
    #[error("The video takes too much of this PC's processor")]
    Heavy,
    #[error("Wallpaper Engine isn't running")]
    Asleep,
    #[error("Wallpaper Engine isn't installed on this PC")]
    Absent,
    #[error("This wallpaper is a program now, and Plumecord doesn't open programs")]
    Program,
}

impl VideoError {
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Type => 10,
            Self::TooLarge => 11,
            Self::TooWide => 12,
            Self::Codec => 13,
            Self::Missing => 14,
            Self::Timeout => 15,
            Self::Failed => 16,
            Self::Hevc => 17,
            Self::Av1 => 18,
            Self::NoMedia => 19,
            Self::InCloud => 20,
            Self::Heavy => 21,
            Self::Asleep => 22,
            Self::Absent => 23,
            Self::Program => 24,
        }
    }

    #[must_use]
    pub const fn from_code(code: i32) -> Self {
        match code {
            10 => Self::Type,
            11 => Self::TooLarge,
            12 => Self::TooWide,
            13 => Self::Codec,
            14 => Self::Missing,
            15 => Self::Timeout,
            17 => Self::Hevc,
            18 => Self::Av1,
            19 => Self::NoMedia,
            20 => Self::InCloud,
            21 => Self::Heavy,
            22 => Self::Asleep,
            23 => Self::Absent,
            24 => Self::Program,
            _ => Self::Failed,
        }
    }
}

#[must_use]
pub fn allowed(size: (u32, u32)) -> bool {
    size.0 > 0
        && size.1 > 0
        && size.0 <= MAX_VIDEO_SIDE
        && size.1 <= MAX_VIDEO_SIDE
        && u64::from(size.0) * u64::from(size.1) <= MAX_VIDEO_PIXELS
}

pub fn probe(path: &Path) -> Result<(u32, u32), VideoError> {
    open(path).map(|(_, size)| size)
}

pub fn open(path: &Path) -> Result<(File, (u32, u32)), VideoError> {
    let mut file = open_plain(path).map_err(|_| {
        if in_cloud(path) {
            VideoError::InCloud
        } else {
            VideoError::Missing
        }
    })?;
    let len = file.metadata().map_err(|_| VideoError::Missing)?.len();
    if len > MAX_VIDEO {
        return Err(VideoError::TooLarge);
    }
    let size = measure(&mut file, len)?;
    if allowed(size) {
        Ok((file, size))
    } else {
        Err(VideoError::TooWide)
    }
}

pub fn measure<R: Read + Seek>(reader: &mut R, len: u64) -> Result<(u32, u32), VideoError> {
    let mut magic = [0; 8];
    read_at(reader, 0, &mut magic).map_err(|_| VideoError::Type)?;
    let found = if &magic[4..] == b"ftyp" {
        mp4(reader, len)
    } else if u64::from(u32::from_be_bytes([magic[0], magic[1], magic[2], magic[3]])) == EBML {
        webm(reader, len)
    } else {
        return Err(VideoError::Type);
    };
    found
        .filter(|&(width, height)| width > 0 && height > 0)
        .ok_or(VideoError::Type)
}

fn read_at<R: Read + Seek>(reader: &mut R, at: u64, buf: &mut [u8]) -> io::Result<()> {
    reader.seek(SeekFrom::Start(at))?;
    reader.read_exact(buf)
}

fn boxes<R: Read + Seek>(reader: &mut R, mut at: u64, end: u64) -> Vec<([u8; 4], u64, u64)> {
    let mut found = Vec::new();
    while at.saturating_add(8) <= end && found.len() < MAX_BOXES {
        let mut head = [0; 8];
        if read_at(reader, at, &mut head).is_err() {
            break;
        }
        let kind = [head[4], head[5], head[6], head[7]];
        let (size, header) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            0 => (end - at, 8),
            1 => {
                let mut large = [0; 8];
                if read_at(reader, at + 8, &mut large).is_err() {
                    break;
                }
                (u64::from_be_bytes(large), 16)
            }
            size => (u64::from(size), 8),
        };
        let Some(next) = at
            .checked_add(size)
            .filter(|&next| size >= header && next <= end)
        else {
            break;
        };
        found.push((kind, at + header, next));
        at = next;
    }
    found
}

fn child<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    kind: [u8; 4],
) -> Option<(u64, u64)> {
    boxes(reader, start, end)
        .into_iter()
        .find(|(found, ..)| *found == kind)
        .map(|(_, start, end)| (start, end))
}

fn mp4<R: Read + Seek>(reader: &mut R, len: u64) -> Option<(u32, u32)> {
    let top = boxes(reader, 0, len);
    let &(kind, start, end) = top.first()?;
    if &kind != b"ftyp" || end - start < 8 || end - start > 1024 {
        return None;
    }
    let mut brands = vec![0; usize::try_from(end - start).ok()?];
    read_at(reader, start, &mut brands).ok()?;
    let listed = brands
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != 1)
        .any(|(_, brand)| BRANDS.contains(&brand));
    if !listed {
        return None;
    }
    let &(_, moov_start, moov_end) = top.iter().find(|(kind, ..)| kind == b"moov")?;
    for (kind, start, end) in boxes(reader, moov_start, moov_end) {
        if &kind != b"trak" {
            continue;
        }
        let Some((mdia_start, mdia_end)) = child(reader, start, end, *b"mdia") else {
            continue;
        };
        let Some((hdlr, hdlr_end)) = child(reader, mdia_start, mdia_end, *b"hdlr") else {
            continue;
        };
        let mut handler = [0; 12];
        if hdlr_end - hdlr < 12
            || read_at(reader, hdlr, &mut handler).is_err()
            || &handler[8..] != b"vide"
        {
            continue;
        }
        let (tkhd, tkhd_end) = child(reader, start, end, *b"tkhd")?;
        let mut version = [0; 1];
        read_at(reader, tkhd, &mut version).ok()?;
        let at = if version[0] == 1 { 88 } else { 76 };
        if tkhd_end - tkhd < at + 8 {
            return None;
        }
        let mut size = [0; 8];
        read_at(reader, tkhd + at, &mut size).ok()?;
        let width = u32::from_be_bytes([size[0], size[1], size[2], size[3]]) >> 16;
        let height = u32::from_be_bytes([size[4], size[5], size[6], size[7]]) >> 16;
        return Some((width, height));
    }
    None
}

fn vint(bytes: &[u8], id: bool) -> Option<(u64, usize, bool)> {
    let first = *bytes.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > if id { 4 } else { 8 } || bytes.len() < len {
        return None;
    }
    let mut value = if id {
        u64::from(first)
    } else {
        u64::from(first) & (0xFF >> len)
    };
    for byte in &bytes[1..len] {
        value = value << 8 | u64::from(*byte);
    }
    let unknown = !id && value == (1 << (7 * len)) - 1;
    Some((value, len, unknown))
}

fn element(bytes: &[u8]) -> Option<(u64, usize, Option<u64>)> {
    let (id, id_len, _) = vint(bytes, true)?;
    let (size, size_len, unknown) = vint(&bytes[id_len..], false)?;
    Some((id, id_len + size_len, (!unknown).then_some(size)))
}

fn elements(bytes: &[u8]) -> Vec<(u64, &[u8])> {
    let mut found = Vec::new();
    let mut rest = bytes;
    while let Some((id, header, Some(size))) = element(rest) {
        let Some(end) = usize::try_from(size)
            .ok()
            .and_then(|size| header.checked_add(size))
        else {
            break;
        };
        if end > rest.len() || found.len() == MAX_BOXES {
            break;
        }
        found.push((id, &rest[header..end]));
        rest = &rest[end..];
    }
    found
}

fn uint(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 4 {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0, |value, byte| value << 8 | u32::from(*byte)),
    )
}

fn read_element<R: Read + Seek>(
    reader: &mut R,
    at: u64,
    len: u64,
) -> Option<(u64, u64, Option<u64>)> {
    let mut head = [0; 12];
    let take = usize::try_from(len.saturating_sub(at).min(12)).ok()?;
    read_at(reader, at, &mut head[..take]).ok()?;
    let (id, header, size) = element(&head[..take])?;
    Some((id, at + header as u64, size))
}

fn body<R: Read + Seek>(reader: &mut R, at: u64, size: u64) -> Option<Vec<u8>> {
    if size > MAX_ELEMENT {
        return None;
    }
    let mut bytes = vec![0; usize::try_from(size).ok()?];
    read_at(reader, at, &mut bytes).ok()?;
    Some(bytes)
}

fn webm<R: Read + Seek>(reader: &mut R, len: u64) -> Option<(u32, u32)> {
    let (id, start, size) = read_element(reader, 0, len)?;
    if id != EBML {
        return None;
    }
    let size = size?;
    let header = body(reader, start, size)?;
    let doc = elements(&header)
        .into_iter()
        .find(|(id, _)| *id == DOC_TYPE)?
        .1;
    if doc != b"webm" {
        return None;
    }
    let (id, mut at, size) = read_element(reader, start + size, len)?;
    if id != SEGMENT {
        return None;
    }
    let end = size.map_or(len, |size| at.saturating_add(size).min(len));
    for _ in 0..MAX_BOXES {
        let (id, start, size) = read_element(reader, at, end)?;
        if id == CLUSTER {
            return None;
        }
        let size = size?;
        if id == TRACKS {
            return tracks(&body(reader, start, size)?);
        }
        at = start.checked_add(size)?;
    }
    None
}

fn tracks(bytes: &[u8]) -> Option<(u32, u32)> {
    elements(bytes)
        .into_iter()
        .filter(|(id, _)| *id == TRACK_ENTRY)
        .find_map(|(_, entry)| {
            let video = elements(entry).into_iter().find(|(id, _)| *id == VIDEO)?.1;
            let fields = elements(video);
            let field = |want| {
                fields
                    .iter()
                    .find(|(id, _)| *id == want)
                    .and_then(|(_, v)| uint(v))
            };
            Some((field(PIXEL_WIDTH)?, field(PIXEL_HEIGHT)?))
        })
}

#[must_use]
pub fn moments(duration: Option<u64>) -> Vec<u64> {
    match duration {
        Some(duration) if duration > 0 => {
            SHARES.iter().map(|share| duration / 100 * share).collect()
        }
        _ => vec![0],
    }
}

#[must_use]
pub fn luma(bgra: &[u8], width: u32, height: u32) -> u8 {
    let (width, height) = (width as usize, height as usize);
    let step = (width.max(height) / 64).max(1);
    let (mut sum, mut count) = (0_u64, 0_u64);
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let at = (y * width + x) * 4;
            let Some(px) = bgra.get(at..at + 3) else {
                continue;
            };
            sum += u64::from(px[0]) * 19 + u64::from(px[1]) * 183 + u64::from(px[2]) * 54;
            count += 256;
        }
    }
    u8::try_from(sum.checked_div(count).unwrap_or(0)).unwrap_or(u8::MAX)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pick {
    best: Option<(usize, u8)>,
    done: bool,
}

impl Pick {
    pub fn offer(&mut self, at: usize, luma: u8) -> bool {
        if self.done {
            return false;
        }
        self.done = luma >= DARK;
        let better = self.best.is_none_or(|(_, best)| luma > best);
        if better {
            self.best = Some((at, luma));
        }
        better
    }

    #[must_use]
    pub const fn done(&self) -> bool {
        self.done
    }

    #[must_use]
    pub fn chosen(&self) -> Option<usize> {
        self.best.map(|(at, _)| at)
    }
}

#[must_use]
pub fn fit(size: (u32, u32), limit: u32) -> (u32, u32) {
    let long = size.0.max(size.1);
    if long <= limit {
        return size;
    }
    let scale = |value: u32| {
        u32::try_from((u64::from(value) * u64::from(limit) + u64::from(long) / 2) / u64::from(long))
            .unwrap_or(1)
            .max(1)
    };
    (scale(size.0), scale(size.1))
}

pub fn still(bgra: &[u8], width: u32, height: u32) -> Result<Vec<u8>, VideoError> {
    if !allowed((width, height)) {
        return Err(VideoError::TooWide);
    }
    if bgra.len() != width as usize * height as usize * 4 {
        return Err(VideoError::Failed);
    }
    let rgb: Vec<u8> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, _]| [r, g, b])
        .collect();
    within(&rgb, (width, height)).ok_or(VideoError::Failed)
}

pub fn collect(mut command: Command, timeout: Duration, cap: usize) -> Result<Vec<u8>, VideoError> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| VideoError::Failed)?;
    let stdout = child.stdout.take().ok_or(VideoError::Failed)?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(cap as u64 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(VideoError::Timeout);
            }
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| VideoError::Failed)?
        .map_err(|_| VideoError::Failed)?;
    finished(status, bytes, cap)
}

fn finished(status: ExitStatus, bytes: Vec<u8>, cap: usize) -> Result<Vec<u8>, VideoError> {
    if !status.success() {
        return Err(status
            .code()
            .map_or(VideoError::Failed, VideoError::from_code));
    }
    if bytes.len() > cap {
        return Err(VideoError::TooLarge);
    }
    if bytes.is_empty() {
        return Err(VideoError::Failed);
    }
    Ok(bytes)
}
