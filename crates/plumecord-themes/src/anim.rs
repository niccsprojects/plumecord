use std::io::Cursor;
use std::num::NonZeroU64;

use gif::{ColorOutput, DecodeOptions, DisposalMethod, MemoryLimit, Repeat};
use image_webp::WebPDecoder;
use png::{BitDepth, BlendOp, ColorType, DisposeOp, Limits, Transformations};

use crate::wallpaper::{ImageError, Kind, be16, be32, box_blur, resized};

pub const MAX_FRAMES: usize = 120;
pub const MAX_SOURCE_FRAMES: usize = 2048;
pub const MAX_SHEET: u64 = 64 << 20;
pub const SHEET_SIDE: u32 = 8192;
pub const ANIM_SIDE: u32 = 4096;
pub const ANIM_PIXELS: u64 = 8_388_608;
pub const MIN_CELL: u32 = 480;
pub const MAX_WORK: u64 = 3_000_000_000;
pub const STEPS: [u32; 6] = [33, 42, 50, 67, 84, 100];
pub const LONGEST: u32 = 3_600_000;
const SLOW: u32 = 100;

type Emit<'a> = dyn FnMut(usize, &[u8], usize) -> bool + 'a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    pub delays: Vec<u32>,
    pub plays: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub keep: Vec<usize>,
    pub delays: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cell: (u32, u32),
    pub columns: u32,
    pub sheet: (u32, u32),
}

#[must_use]
pub fn timeline(bytes: &[u8], kind: Kind) -> Option<Timeline> {
    let (delays, plays) = match kind {
        Kind::Gif => gif_delays(bytes)?,
        Kind::Png => apng_delays(bytes)?,
        Kind::Webp => webp_delays(bytes)?,
        Kind::Jpeg => return None,
    };
    (delays.len() > 1).then_some(Timeline { delays, plays })
}

#[must_use]
pub fn holds(delays: &[u32], held: &[bool]) -> Vec<(usize, u32)> {
    let mut frames: Vec<(usize, u32)> = Vec::new();
    for (index, &ms) in delays.iter().enumerate() {
        match frames.last_mut() {
            Some(last) if held.get(index) == Some(&true) => last.1 = last.1.saturating_add(ms),
            _ => frames.push((index, ms)),
        }
    }
    frames
}

#[must_use]
pub fn plan(frames: &[(usize, u32)]) -> Option<Plan> {
    if frames.len() < 2 || frames.len() > MAX_SOURCE_FRAMES {
        return None;
    }
    let mut step = STEPS[0];
    let mut tried = 0;
    loop {
        let plan = merge(frames, step);
        if plan.keep.len() <= MAX_FRAMES {
            return (plan.keep.len() > 1).then_some(plan);
        }
        tried += 1;
        step = STEPS
            .get(tried)
            .copied()
            .unwrap_or_else(|| step.saturating_add(step / 4));
    }
}

#[must_use]
pub fn affordable(frames: usize, canvas: (u32, u32)) -> bool {
    frames as u64 * 2 * u64::from(canvas.0) * u64::from(canvas.1) <= MAX_WORK
}

fn merge(frames: &[(usize, u32)], step: u32) -> Plan {
    let mut plan = Plan {
        keep: Vec::new(),
        delays: Vec::new(),
    };
    let mut longest = 0;
    for &(index, ms) in frames {
        match plan.keep.last_mut().zip(plan.delays.last_mut()) {
            Some((kept, total)) if *total < step && ms < step => {
                *total = total.saturating_add(ms);
                if ms > longest {
                    (*kept, longest) = (index, ms);
                }
            }
            _ => {
                plan.keep.push(index);
                plan.delays.push(ms);
                longest = ms;
            }
        }
    }
    plan
}

pub fn held(
    bytes: &[u8],
    kind: Kind,
    canvas: (u32, u32),
    count: usize,
) -> Result<Vec<bool>, ImageError> {
    let mut held = Vec::with_capacity(count);
    let mut before: Vec<u8> = Vec::new();
    frames(bytes, kind, canvas, &mut |_, pixels: &[u8], _| {
        held.push(before == pixels);
        before.clear();
        before.extend_from_slice(pixels);
        held.len() < count
    })?;
    Ok(held)
}

#[must_use]
pub fn grid(ideal: (u32, u32), natural_long: u32, count: usize) -> Option<Grid> {
    let count = u32::try_from(count).ok().filter(|count| *count > 0)?;
    let (width, height) = (u64::from(ideal.0), u64::from(ideal.1));
    if width == 0 || height == 0 {
        return None;
    }
    let floor = u64::from(MIN_CELL.min(natural_long)).min(width.max(height));
    let mut long = width.max(height);
    loop {
        let (w, h) = if width >= height {
            (long, (height * long / width).max(1))
        } else {
            ((width * long / height).max(1), long)
        };
        let side = u64::from(SHEET_SIDE);
        let widest = (side / (w + 2)).min(u64::from(count)).max(1);
        let rows = u64::from(count).div_ceil(widest);
        let columns = u64::from(count).div_ceil(rows);
        let sheet = (columns * (w + 2), rows * (h + 2));
        if sheet.0 <= side && sheet.1 <= side && sheet.0 * sheet.1 * 4 <= MAX_SHEET {
            let narrow = |value: u64| u32::try_from(value).ok();
            return Some(Grid {
                cell: (narrow(w)?, narrow(h)?),
                columns: narrow(columns)?,
                sheet: (narrow(sheet.0)?, narrow(sheet.1)?),
            });
        }
        if long <= floor {
            return None;
        }
        long = (long - long / 32 - 1).max(floor);
    }
}

pub fn sheet(
    bytes: &[u8],
    kind: Kind,
    canvas: (u32, u32),
    plan: &Plan,
    grid: &Grid,
    radius: usize,
) -> Result<Vec<u8>, ImageError> {
    let (sheet_w, sheet_h) = (grid.sheet.0 as usize, grid.sheet.1 as usize);
    let mut sheet = vec![0_u8; sheet_w * sheet_h * 3];
    let mut slot = 0;
    let mut emit = |index: usize, pixels: &[u8], channels: usize| {
        if plan.keep.get(slot) == Some(&index) {
            let mut cell = resized(pixels, channels, canvas, grid.cell);
            if radius > 0 {
                for _ in 0..3 {
                    box_blur(
                        &mut cell,
                        grid.cell.0 as usize,
                        grid.cell.1 as usize,
                        radius,
                    );
                }
            }
            blit(&mut sheet, grid, slot, &cell);
            slot += 1;
        }
        slot < plan.keep.len()
    };
    frames(bytes, kind, canvas, &mut emit)?;
    if slot == plan.keep.len() {
        Ok(sheet)
    } else {
        Err(ImageError::Damaged)
    }
}

pub fn first(bytes: &[u8], kind: Kind, canvas: (u32, u32)) -> Result<(Vec<u8>, usize), ImageError> {
    if kind == Kind::Webp {
        let mut decoder = webp(bytes, canvas)?;
        if !decoder.is_animated() {
            let size = decoder.output_buffer_size().ok_or(ImageError::TooLarge)?;
            let channels = channels(size, canvas)?;
            let mut pixels = vec![0; size];
            decoder
                .read_image(&mut pixels)
                .map_err(|_| ImageError::Damaged)?;
            return Ok((pixels, channels));
        }
    }
    let mut out = None;
    frames(bytes, kind, canvas, &mut |_, pixels: &[u8], channels| {
        out = Some((pixels.to_vec(), channels));
        false
    })?;
    out.ok_or(ImageError::Damaged)
}

fn frames(bytes: &[u8], kind: Kind, canvas: (u32, u32), emit: &mut Emit) -> Result<(), ImageError> {
    match kind {
        Kind::Gif => gif_frames(bytes, canvas, emit),
        Kind::Png => apng_frames(bytes, canvas, emit),
        Kind::Webp => webp_frames(bytes, canvas, emit),
        Kind::Jpeg => Err(ImageError::Type),
    }
}

fn blit(sheet: &mut [u8], grid: &Grid, slot: usize, cell: &[u8]) {
    let (cw, ch) = (grid.cell.0 as usize, grid.cell.1 as usize);
    let columns = grid.columns as usize;
    let stride = grid.sheet.0 as usize * 3;
    let left = (slot % columns) * (cw + 2);
    let top = (slot / columns) * (ch + 2);
    for y in 0..ch + 2 {
        let from = y.saturating_sub(1).min(ch - 1);
        let source = &cell[from * cw * 3..(from + 1) * cw * 3];
        let row = (top + y) * stride + left * 3;
        let line = &mut sheet[row..row + (cw + 2) * 3];
        line[..3].copy_from_slice(&source[..3]);
        line[3..3 + cw * 3].copy_from_slice(source);
        line[(cw + 1) * 3..].copy_from_slice(&source[(cw - 1) * 3..]);
    }
}

fn canvas_bytes(canvas: (u32, u32)) -> Result<usize, ImageError> {
    usize::try_from(u64::from(canvas.0) * u64::from(canvas.1) * 4).map_err(|_| ImageError::TooLarge)
}

const fn channels(size: usize, canvas: (u32, u32)) -> Result<usize, ImageError> {
    let pixels = canvas.0 as usize * canvas.1 as usize;
    match size.checked_div(pixels) {
        Some(channels @ (3 | 4)) if channels * pixels == size => Ok(channels),
        _ => Err(ImageError::Damaged),
    }
}

const fn delay(ms: u32) -> u32 {
    if ms <= 10 {
        SLOW
    } else if ms > LONGEST {
        LONGEST
    } else {
        ms
    }
}

fn gif_delays(bytes: &[u8]) -> Option<(Vec<u32>, u32)> {
    let mut options = DecodeOptions::new();
    options.skip_frame_decoding(true);
    let mut decoder = options.read_info(Cursor::new(bytes)).ok()?;
    let mut delays = Vec::new();
    while let Some(frame) = decoder.read_next_frame().ok()? {
        delays.push(delay(u32::from(frame.delay) * 10));
        if delays.len() > MAX_SOURCE_FRAMES {
            break;
        }
    }
    let plays = match decoder.repeat() {
        Repeat::Infinite => 0,
        Repeat::Finite(count) => u32::from(count.max(1)),
    };
    Some((delays, plays))
}

fn apng_delays(bytes: &[u8]) -> Option<(Vec<u32>, u32)> {
    let mut at = 8;
    let mut animated = false;
    let mut plays = 0;
    let mut delays = Vec::new();
    while let Some(head) = bytes.get(at..at + 8) {
        let len = usize::try_from(be32(&head[..4])).ok()?;
        let data = bytes.get(at + 8..at.checked_add(8)?.checked_add(len)?)?;
        match &head[4..8] {
            b"acTL" => {
                animated = true;
                plays = be32(data.get(4..8)?);
            }
            b"fcTL" if animated => {
                let num = u32::from(be16(data.get(20..22)?));
                let den = match be16(data.get(22..24)?) {
                    0 => 100,
                    den => u32::from(den),
                };
                delays.push(delay(num.saturating_mul(1000) / den));
                if delays.len() > MAX_SOURCE_FRAMES {
                    break;
                }
            }
            b"IDAT" if !animated => return None,
            b"IEND" => break,
            _ => {}
        }
        at = at.checked_add(12)?.checked_add(len)?;
    }
    animated.then_some((delays, plays))
}

fn webp_delays(bytes: &[u8]) -> Option<(Vec<u32>, u32)> {
    if bytes.get(12..16)? != b"VP8X" || bytes.get(20)? & 0x02 == 0 {
        return None;
    }
    let mut at = 12;
    let mut plays = 0;
    let mut delays = Vec::new();
    while let Some(head) = bytes.get(at..at + 8) {
        let len = usize::try_from(u32::from_le_bytes([head[4], head[5], head[6], head[7]])).ok()?;
        if &head[..4] == b"ANIM" {
            let data = bytes.get(at + 12..at + 14)?;
            plays = u32::from(u16::from_le_bytes([data[0], data[1]]));
        }
        if &head[..4] == b"ANMF" {
            let data = bytes.get(at + 8..at + 24)?;
            delays.push(delay(u32::from_le_bytes([data[12], data[13], data[14], 0])));
            if delays.len() > MAX_SOURCE_FRAMES {
                break;
            }
        }
        at = at.checked_add(8)?.checked_add(len)?.checked_add(len & 1)?;
    }
    Some((delays, plays))
}

fn inside(canvas: (u32, u32), left: u32, top: u32, width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && u64::from(left) + u64::from(width) <= u64::from(canvas.0)
        && u64::from(top) + u64::from(height) <= u64::from(canvas.1)
}

fn clear(canvas: &mut [u8], size: (u32, u32), rect: (u32, u32, u32, u32)) {
    let (left, top, width, height) = (
        rect.0 as usize,
        rect.1 as usize,
        rect.2 as usize,
        rect.3 as usize,
    );
    let stride = size.0 as usize * 4;
    for y in top..top + height {
        canvas[y * stride + left * 4..y * stride + (left + width) * 4].fill(0);
    }
}

fn gif_frames(bytes: &[u8], canvas: (u32, u32), emit: &mut Emit) -> Result<(), ImageError> {
    let size = canvas_bytes(canvas)?;
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options.set_memory_limit(MemoryLimit::Bytes(
        NonZeroU64::new(size as u64).ok_or(ImageError::Damaged)?,
    ));
    let mut decoder = options
        .read_info(Cursor::new(bytes))
        .map_err(|_| ImageError::Damaged)?;
    if (u32::from(decoder.width()), u32::from(decoder.height())) != canvas {
        return Err(ImageError::Damaged);
    }
    let mut pixels = vec![0_u8; size];
    let mut saved = Vec::new();
    let stride = canvas.0 as usize * 4;
    let mut index = 0;
    while let Some(frame) = decoder.read_next_frame().map_err(|_| ImageError::Damaged)? {
        let rect = (
            u32::from(frame.left),
            u32::from(frame.top),
            u32::from(frame.width),
            u32::from(frame.height),
        );
        let (fw, fh) = (rect.2 as usize, rect.3 as usize);
        if !inside(canvas, rect.0, rect.1, rect.2, rect.3) || frame.buffer.len() != fw * fh * 4 {
            return Err(ImageError::Damaged);
        }
        if frame.dispose == DisposalMethod::Previous {
            saved.clone_from(&pixels);
        }
        for (y, line) in frame.buffer.chunks_exact(fw * 4).enumerate() {
            let row = (rect.1 as usize + y) * stride + rect.0 as usize * 4;
            for (dst, src) in pixels[row..row + fw * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(line.as_chunks::<4>().0)
            {
                if src[3] != 0 {
                    *dst = *src;
                }
            }
        }
        if !emit(index, &pixels, 4) {
            return Ok(());
        }
        match frame.dispose {
            DisposalMethod::Background => clear(&mut pixels, canvas, rect),
            DisposalMethod::Previous if saved.len() == pixels.len() => {
                std::mem::swap(&mut pixels, &mut saved);
            }
            _ => {}
        }
        index += 1;
    }
    Ok(())
}

const fn rgba(px: &[u8]) -> [u8; 4] {
    match *px {
        [g] => [g, g, g, 255],
        [g, a] => [g, g, g, a],
        [r, g, b] => [r, g, b, 255],
        [r, g, b, a] => [r, g, b, a],
        _ => [0; 4],
    }
}

fn over(dst: &mut [u8], src: [u8; 4]) {
    let sa = u32::from(src[3]);
    if sa == 255 {
        dst.copy_from_slice(&src);
    } else if sa > 0 {
        let da = u32::from(dst[3]) * (255 - sa) / 255;
        let total = sa + da;
        for c in 0..3 {
            dst[c] = u8::try_from((u32::from(src[c]) * sa + u32::from(dst[c]) * da) / total)
                .unwrap_or(u8::MAX);
        }
        dst[3] = u8::try_from(total).unwrap_or(u8::MAX);
    }
}

fn apng_frames(bytes: &[u8], canvas: (u32, u32), emit: &mut Emit) -> Result<(), ImageError> {
    let size = canvas_bytes(canvas)?;
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), Limits { bytes: size });
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| ImageError::Damaged)?;
    if reader.info().size() != canvas || reader.info().interlaced {
        return Err(ImageError::Damaged);
    }
    let len = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
    if len > size {
        return Err(ImageError::TooLarge);
    }
    let mut buffer = vec![0_u8; len];
    let mut pixels = vec![0_u8; size];
    let mut saved = Vec::new();
    let stride = canvas.0 as usize * 4;
    let mut index = 0;
    loop {
        let out = reader
            .next_frame(&mut buffer)
            .map_err(|_| ImageError::Damaged)?;
        let Some(control) = reader.info().frame_control else {
            continue;
        };
        let channels = match out.color_type {
            ColorType::Grayscale => 1,
            ColorType::GrayscaleAlpha => 2,
            ColorType::Rgb => 3,
            ColorType::Rgba => 4,
            ColorType::Indexed => return Err(ImageError::Damaged),
        };
        let rect = (
            control.x_offset,
            control.y_offset,
            control.width,
            control.height,
        );
        let (fw, fh) = (rect.2 as usize, rect.3 as usize);
        if (out.width, out.height) != (rect.2, rect.3)
            || out.bit_depth != BitDepth::Eight
            || out.line_size != fw * channels
            || !inside(canvas, rect.0, rect.1, rect.2, rect.3)
            || buffer.len() < fw * fh * channels
        {
            return Err(ImageError::Damaged);
        }
        let dispose = match control.dispose_op {
            DisposeOp::Previous if index == 0 => DisposeOp::Background,
            other => other,
        };
        if dispose == DisposeOp::Previous {
            saved.clone_from(&pixels);
        }
        let replace = index == 0 || control.blend_op == BlendOp::Source;
        for (y, line) in buffer[..fw * fh * channels]
            .chunks_exact(fw * channels)
            .enumerate()
        {
            let row = (rect.1 as usize + y) * stride + rect.0 as usize * 4;
            for (dst, src) in pixels[row..row + fw * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(line.chunks_exact(channels))
            {
                if replace {
                    *dst = rgba(src);
                } else {
                    over(dst, rgba(src));
                }
            }
        }
        if !emit(index, &pixels, 4) {
            return Ok(());
        }
        match dispose {
            DisposeOp::Background => clear(&mut pixels, canvas, rect),
            DisposeOp::Previous if saved.len() == pixels.len() => {
                std::mem::swap(&mut pixels, &mut saved);
            }
            _ => {}
        }
        index += 1;
    }
}

fn webp(bytes: &[u8], canvas: (u32, u32)) -> Result<WebPDecoder<Cursor<&[u8]>>, ImageError> {
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(|_| ImageError::Damaged)?;
    decoder.set_memory_limit(canvas_bytes(canvas)?.saturating_mul(2));
    if decoder.dimensions() != canvas {
        return Err(ImageError::Damaged);
    }
    Ok(decoder)
}

fn webp_frames(bytes: &[u8], canvas: (u32, u32), emit: &mut Emit) -> Result<(), ImageError> {
    let mut decoder = webp(bytes, canvas)?;
    if !decoder.is_animated() {
        return Err(ImageError::Damaged);
    }
    let size = decoder.output_buffer_size().ok_or(ImageError::TooLarge)?;
    if size > canvas_bytes(canvas)? {
        return Err(ImageError::TooLarge);
    }
    let channels = channels(size, canvas)?;
    let mut pixels = vec![0_u8; size];
    let mut index = 0;
    loop {
        decoder
            .read_frame(&mut pixels)
            .map_err(|_| ImageError::Damaged)?;
        if !emit(index, &pixels, channels) {
            return Ok(());
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, MAX_FRAMES, MAX_WORK, affordable, holds, plan};

    #[test]
    fn decode_work_is_capped_per_sheet() {
        let canvas = (4096, 2048);
        let pixels = 4096 * 2048;
        let fits = usize::try_from(MAX_WORK / pixels / 2).unwrap();
        assert!(affordable(fits, canvas));
        assert!(!affordable(fits + 1, canvas));
        assert!(affordable(2000, (64, 48)));
    }

    #[test]
    fn the_longest_frame_stands_for_the_ones_folded_into_it() {
        let shown = |delays: &[u32]| {
            let plan = plan(&holds(delays, &[])).unwrap();
            plan.keep.into_iter().zip(plan.delays).collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&[40, 20, 3000, 40]),
            [(0, 40), (1, 20), (2, 3000), (3, 40)]
        );
        assert_eq!(shown(&[10, 20, 20, 40]), [(1, 50), (3, 40)]);
        let many = [20, 20, 20, 900].repeat(100);
        let plan = plan(&holds(&many, &[])).unwrap();
        assert!(plan.keep.len() <= MAX_FRAMES, "{}", plan.keep.len());
        assert_eq!(plan.delays.iter().sum::<u32>(), many.iter().sum::<u32>());
        for (index, ms) in plan.keep.iter().zip(&plan.delays) {
            assert!(*ms < 900 || index % 4 == 3, "{index} {ms}");
        }
    }

    #[test]
    fn a_long_hold_takes_one_cell() {
        let delays = [50; 400];
        let mut held = [true; 400];
        for moving in [0, 1, 2, 399] {
            held[moving] = false;
        }
        let frames = holds(&delays, &held);
        assert_eq!(frames, [(0, 50), (1, 50), (2, 50 * 397), (399, 50)]);
        let plan = plan(&frames).unwrap();
        assert_eq!(plan.keep, [0, 1, 2, 399]);
        assert_eq!(plan.delays.iter().sum::<u32>(), 50 * 400);
    }

    #[test]
    fn too_many_frames_merge_evenly_and_keep_the_duration() {
        let delays: Vec<u32> = (0..1500).map(|index| 100 + index % 7).collect();
        let total: u32 = delays.iter().sum();
        let plan = plan(&holds(&delays, &[])).unwrap();
        assert!(plan.keep.len() <= MAX_FRAMES && plan.keep.len() > MAX_FRAMES / 2);
        assert_eq!(plan.delays.iter().sum::<u32>(), total);
        assert!(*plan.keep.last().unwrap() > 1500 - 1500 / 60);
        let (short, long) = (
            *plan.delays[..plan.delays.len() - 1].iter().min().unwrap(),
            *plan.delays.iter().max().unwrap(),
        );
        assert!(long - short <= 110, "{short} {long}");
    }
}
