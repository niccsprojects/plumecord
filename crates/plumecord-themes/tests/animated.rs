use std::borrow::Cow;
use std::fs;

use plumecord_themes::store::{Dirs, keep_image};
use plumecord_themes::wallpaper::{
    Entry, ImageError, Kind, Reach, Strip, cached, decodes, dimensions, load, moves, prepare, sniff,
};
use proptest::prelude::*;
use tempfile::TempDir;

const COLORS: [[u8; 3]; 6] = [
    [250, 10, 10],
    [10, 250, 10],
    [10, 10, 250],
    [250, 250, 10],
    [10, 250, 250],
    [250, 10, 250],
];

fn setup() -> (TempDir, Dirs) {
    let temp = tempfile::tempdir().unwrap();
    let dirs = Dirs {
        home: temp.path().join("home"),
        themes: temp.path().join("themes"),
    };
    fs::create_dir_all(&dirs.home).unwrap();
    fs::create_dir_all(&dirs.themes).unwrap();
    (temp, dirs)
}

struct GifFrame {
    color: [u8; 3],
    delay: u16,
    rect: (u16, u16, u16, u16),
}

fn gif_of(size: (u16, u16), frames: &[GifFrame]) -> Vec<u8> {
    gif_played(size, frames, Some(gif::Repeat::Infinite))
}

fn gif_played(size: (u16, u16), frames: &[GifFrame], repeat: Option<gif::Repeat>) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, size.0, size.1, &[]).unwrap();
        if let Some(repeat) = repeat {
            encoder.set_repeat(repeat).unwrap();
        }
        for frame in frames {
            let (left, top, width, height) = frame.rect;
            encoder
                .write_frame(&gif::Frame {
                    left,
                    top,
                    width,
                    height,
                    delay: frame.delay,
                    palette: Some(frame.color.to_vec()),
                    buffer: Cow::Owned(vec![0; usize::from(width) * usize::from(height)]),
                    ..gif::Frame::default()
                })
                .unwrap();
        }
    }
    bytes
}

fn solid_gif(size: (u16, u16), count: usize, delay: u16) -> Vec<u8> {
    let frames: Vec<GifFrame> = (0..count)
        .map(|index| GifFrame {
            color: COLORS[index % COLORS.len()],
            delay,
            rect: (0, 0, size.0, size.1),
        })
        .collect();
    gif_of(size, &frames)
}

fn apng_of(size: (u32, u32), colors: &[[u8; 3]], delay_ms: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size.0, size.1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .set_animated(u32::try_from(colors.len()).unwrap(), 0)
        .unwrap();
    encoder.set_frame_delay(delay_ms, 1000).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for color in colors {
        let pixels: Vec<u8> = (0..size.0 * size.1).flat_map(|_| *color).collect();
        writer.write_image_data(&pixels).unwrap();
    }
    writer.finish().unwrap();
    bytes
}

const fn le24(value: u32) -> [u8; 3] {
    let [a, b, c, _] = value.to_le_bytes();
    [a, b, c]
}

fn riff_chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn vp8l(size: (u32, u32), color: [u8; 3]) -> Vec<u8> {
    let pixels: Vec<u8> = (0..size.0 * size.1)
        .flat_map(|_| [color[0], color[1], color[2], 255])
        .collect();
    let mut still = Vec::new();
    image_webp::WebPEncoder::new(&mut still)
        .encode(&pixels, size.0, size.1, image_webp::ColorType::Rgba8)
        .unwrap();
    still[12..].to_vec()
}

fn webp_of(size: (u32, u32), frames: &[([u8; 3], (u32, u32))], delay_ms: u32) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    let mut header = vec![0x12, 0, 0, 0];
    header.extend(le24(size.0 - 1));
    header.extend(le24(size.1 - 1));
    body.extend(riff_chunk(*b"VP8X", &header));
    body.extend(riff_chunk(*b"ANIM", &[0, 0, 0, 0, 0, 0]));
    for (color, at) in frames {
        let mut data = Vec::new();
        data.extend(le24(at.0 / 2));
        data.extend(le24(at.1 / 2));
        data.extend(le24(size.0 - 1));
        data.extend(le24(size.1 - 1));
        data.extend(le24(delay_ms));
        data.push(0b10);
        data.extend(vp8l(size, *color));
        body.extend(riff_chunk(*b"ANMF", &data));
    }
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
    bytes.extend(body);
    bytes
}

fn pixel(bytes: &[u8], at: (u32, u32)) -> [u8; 3] {
    let prepared = prepare(bytes, (8192, 8192), 0.0, 0).unwrap();
    let index = (at.1 * prepared.width + at.0) as usize * 4;
    let px = &prepared.pixels[index..index + 3];
    [px[0], px[1], px[2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3)
}

fn entry_pixel(entry: &Entry, at: (u32, u32)) -> [u8; 3] {
    let bytes = load(&entry.path).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    let index = (at.1 * info.width + at.0) as usize * 3;
    [pixels[index], pixels[index + 1], pixels[index + 2]]
}

fn frame_color(entry: &Entry, strip: &Strip, frame: usize) -> [u8; 3] {
    let (x, y) = strip.origin(frame);
    entry_pixel(entry, (x + strip.cell.0 / 2, y + strip.cell.1 / 2))
}

fn assert_caps(entry: &Entry) {
    let strip = entry.strip.as_ref().unwrap();
    assert!((2..=120).contains(&strip.delays.len()));
    assert!(entry.width <= 8192 && entry.height <= 8192);
    assert!(u64::from(entry.width) * u64::from(entry.height) * 4 <= 64 << 20);
    let rows = u32::try_from(strip.delays.len())
        .unwrap()
        .div_ceil(strip.columns);
    assert!(strip.columns * (strip.cell.0 + 2) <= entry.width);
    assert!(rows * (strip.cell.1 + 2) <= entry.height);
    assert!(fs::metadata(&entry.path).unwrap().len() <= 52 << 20);
}

#[test]
fn gif_becomes_one_sealed_sheet() {
    let (_temp, dirs) = setup();
    let gif = solid_gif((64, 48), 6, 5);
    assert_eq!(sniff(&gif), Some(Kind::Gif));
    assert_eq!(dimensions(&gif), Ok((64, 48)));
    assert!(moves(&gif));
    let sha = keep_image(&gif, &dirs).unwrap();
    let before = decodes();
    let entry = cached(&sha, (512, 512), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    assert!(
        entry
            .path
            .to_string_lossy()
            .ends_with(&format!("{sha}-b00-a2.png"))
    );
    let strip = entry.strip.clone().unwrap();
    assert_eq!(strip.delays, vec![50; 6]);
    assert_eq!(strip.plays, 0);
    assert_eq!(strip.cell, (256, 192));
    assert_caps(&entry);
    for (frame, color) in COLORS.iter().enumerate() {
        assert!(near(frame_color(&entry, &strip, frame), *color), "{frame}");
    }
    let again = cached(&sha, (512, 512), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    assert_eq!(again, entry);
    assert_eq!(decodes() - before, 1);
}

#[test]
fn resizing_reuses_one_sheet_for_every_window_size() {
    let (_temp, dirs) = setup();
    let sha = keep_image(&solid_gif((640, 360), 120, 4), &dirs).unwrap();
    let before = decodes();
    let first = cached(&sha, (512, 512), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    for size in [
        (1280, 720),
        (1920, 1080),
        (2560, 1440),
        (800, 600),
        (3840, 2160),
    ] {
        assert_eq!(
            cached(&sha, size, 0, true, Reach::Natural, &dirs, &[]).unwrap(),
            first
        );
    }
    assert_eq!(decodes() - before, 1);
    assert_eq!(fs::read_dir(dirs.cache()).unwrap().count(), 1);
}

#[test]
fn apng_and_webp_animate_too() {
    let (_temp, dirs) = setup();
    let colors = &COLORS[..3];
    let apng = apng_of((40, 30), colors, 80);
    let webp = webp_of(
        (40, 30),
        &colors
            .iter()
            .map(|color| (*color, (0, 0)))
            .collect::<Vec<_>>(),
        80,
    );
    assert_eq!(sniff(&webp), Some(Kind::Webp));
    assert_eq!(dimensions(&webp), Ok((40, 30)));
    for bytes in [apng, webp] {
        assert!(moves(&bytes));
        let sha = keep_image(&bytes, &dirs).unwrap();
        let entry = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[]).unwrap();
        let strip = entry.strip.clone().unwrap();
        assert_eq!(strip.delays, vec![80; 3]);
        assert_caps(&entry);
        for (frame, color) in colors.iter().enumerate() {
            assert!(near(frame_color(&entry, &strip, frame), *color), "{frame}");
        }
    }
}

#[test]
fn animate_off_and_stills_keep_the_first_frame() {
    let (_temp, dirs) = setup();
    let gif = solid_gif((64, 48), 4, 10);
    let sha = keep_image(&gif, &dirs).unwrap();
    let entry = cached(&sha, (512, 512), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    assert_eq!(entry.strip, None);
    assert!(near(entry_pixel(&entry, (5, 5)), COLORS[0]));
    assert!(near(pixel(&gif, (5, 5)), COLORS[0]));
    let webp = webp_of((40, 30), &[(COLORS[2], (0, 0)), (COLORS[1], (0, 0))], 50);
    assert!(near(pixel(&webp, (5, 5)), COLORS[2]));
    let one = solid_gif((64, 48), 1, 10);
    assert!(!moves(&one));
    let sha = keep_image(&one, &dirs).unwrap();
    assert_eq!(
        cached(&sha, (512, 512), 0, true, Reach::Natural, &dirs, &[])
            .unwrap()
            .strip,
        None
    );
}

#[test]
fn fast_frames_merge_to_thirty_fps() {
    let (_temp, dirs) = setup();
    let sha = keep_image(&solid_gif((16, 16), 20, 2), &dirs).unwrap();
    let strip = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[])
        .unwrap()
        .strip
        .unwrap();
    assert_eq!(strip.delays, vec![40; 10]);
    let sha = keep_image(&solid_gif((16, 16), 4, 1), &dirs).unwrap();
    let strip = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[])
        .unwrap()
        .strip
        .unwrap();
    assert_eq!(strip.delays, vec![100; 4]);
}

#[test]
fn long_animations_slow_down_and_keep_their_length() {
    let (_temp, dirs) = setup();
    let sha = keep_image(&solid_gif((8, 8), 300, 4), &dirs).unwrap();
    let entry = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    assert_eq!(entry.strip.as_ref().unwrap().delays, vec![120; 100]);
    assert_caps(&entry);
    let sha = keep_image(&solid_gif((8, 8), 1000, 4), &dirs).unwrap();
    let entry = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    let strip = entry.strip.clone().unwrap();
    assert_caps(&entry);
    assert_eq!(strip.delays.iter().sum::<u32>(), 40_000);
    assert!(strip.delays.len() > 60);
    let sha = keep_image(&solid_gif((8, 8), 2100, 4), &dirs).unwrap();
    assert_eq!(
        cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[])
            .unwrap()
            .strip,
        None
    );
}

fn framed(colors: &[(usize, u16)]) -> Vec<GifFrame> {
    colors
        .iter()
        .map(|&(color, delay)| GifFrame {
            color: COLORS[color],
            delay,
            rect: (0, 0, 16, 16),
        })
        .collect()
}

#[test]
fn every_frame_keeps_its_own_delay() {
    let (_temp, dirs) = setup();
    let gif = gif_of((16, 16), &framed(&[(0, 4), (1, 200), (2, 4), (3, 9000)]));
    let sha = keep_image(&gif, &dirs).unwrap();
    let entry = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    let strip = entry.strip.clone().unwrap();
    assert_eq!(strip.delays, [40, 2000, 40, 90_000]);
    for (frame, color) in COLORS[..4].iter().enumerate() {
        assert!(near(frame_color(&entry, &strip, frame), *color));
    }
}

#[test]
fn a_held_picture_takes_one_cell() {
    let (_temp, dirs) = setup();
    let mut frames = vec![(0, 5), (1, 5)];
    frames.extend([(2, 5); 200]);
    frames.push((3, 5));
    let sha = keep_image(&gif_of((16, 16), &framed(&frames)), &dirs).unwrap();
    let entry = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    let strip = entry.strip.clone().unwrap();
    assert_eq!(strip.delays, [50, 50, 10_000, 50]);
    assert_eq!(strip.columns, 4);
    assert!(near(frame_color(&entry, &strip, 2), COLORS[2]));
    assert!(near(frame_color(&entry, &strip, 3), COLORS[3]));
    let still = gif_of((16, 16), &framed(&[(4, 5); 30]));
    assert!(moves(&still));
    let sha = keep_image(&still, &dirs).unwrap();
    assert_eq!(
        cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[])
            .unwrap()
            .strip,
        None
    );
}

#[test]
fn the_files_own_loop_count_is_kept() {
    let (_temp, dirs) = setup();
    let frames = framed(&[(0, 5), (1, 5)]);
    let plays = |bytes: &[u8]| {
        let sha = keep_image(bytes, &dirs).unwrap();
        cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[])
            .unwrap()
            .strip
            .unwrap()
            .plays
    };
    assert_eq!(plays(&gif_played((16, 16), &frames, None)), 1);
    assert_eq!(
        plays(&gif_played((16, 16), &frames, Some(gif::Repeat::Finite(3)))),
        3
    );
    assert_eq!(
        plays(&gif_played((16, 16), &frames, Some(gif::Repeat::Infinite))),
        0
    );
    let mut once = apng_of((40, 30), &COLORS[..3], 80);
    let actl = once.windows(4).position(|kind| kind == b"acTL").unwrap();
    once[actl + 8..actl + 12].copy_from_slice(&1_u32.to_be_bytes());
    let crc = crc32fast::hash(&once[actl..actl + 12]);
    once[actl + 12..actl + 16].copy_from_slice(&crc.to_be_bytes());
    assert_eq!(plays(&once), 1);
    let mut twice = webp_of((40, 30), &[(COLORS[0], (0, 0)), (COLORS[1], (0, 0))], 80);
    let anim = twice.windows(4).position(|kind| kind == b"ANIM").unwrap();
    twice[anim + 12] = 2;
    assert_eq!(plays(&twice), 2);
}

#[test]
fn a_full_sheet_stays_inside_its_caps() {
    let (_temp, dirs) = setup();
    let sha = keep_image(&solid_gif((640, 360), 120, 4), &dirs).unwrap();
    let entry = cached(&sha, (2560, 1440), 0, true, Reach::Natural, &dirs, &[]).unwrap();
    assert_caps(&entry);
    let strip = entry.strip.clone().unwrap();
    assert_eq!(strip.delays.len(), 120);
    assert!((480..=640).contains(&strip.cell.0), "{:?}", strip.cell);
    assert!(near(frame_color(&entry, &strip, 119), COLORS[119 % 6]));
}

#[test]
fn hostile_animations_fall_back_to_a_still() {
    let (_temp, dirs) = setup();
    let wide = solid_gif((5000, 8), 3, 10);
    let outside = gif_of(
        (64, 48),
        &[
            GifFrame {
                color: COLORS[0],
                delay: 10,
                rect: (0, 0, 64, 48),
            },
            GifFrame {
                color: COLORS[1],
                delay: 10,
                rect: (60, 40, 16, 16),
            },
        ],
    );
    let full = solid_gif((64, 48), 6, 10);
    let cut = full[..full.len() - 20].to_vec();
    let webp_outside = webp_of((40, 30), &[(COLORS[3], (0, 0)), (COLORS[4], (8, 8))], 50);
    for (name, bytes) in [
        ("wide", wide),
        ("outside", outside),
        ("cut", cut),
        ("webp outside", webp_outside),
    ] {
        let sha = keep_image(&bytes, &dirs).unwrap();
        let entry = cached(&sha, (256, 256), 0, true, Reach::Natural, &dirs, &[]);
        let entry = entry.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(entry.strip, None, "{name}");
    }
    let mut lying = solid_gif((64, 48), 2, 10);
    lying[6..10].copy_from_slice(&[0x10, 0x27, 0x10, 0x27]);
    assert_eq!(dimensions(&lying), Err(ImageError::TooWide));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn animated_decode_never_panics(
        which in 0..3_usize,
        flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..8),
        size in (1..3000_u32, 1..3000_u32),
        blur in 0..41_u8,
    ) {
        let mut bytes = match which {
            0 => solid_gif((24, 16), 5, 3),
            1 => apng_of((24, 16), &COLORS[..4], 40),
            _ => webp_of((24, 16), &[(COLORS[0], (0, 0)), (COLORS[5], (0, 0))], 60),
        };
        for (at, value) in flips {
            let at = 16 + at % (bytes.len() - 16);
            bytes[at] = value;
        }
        let (_temp, dirs) = setup();
        if let Ok(sha) = keep_image(&bytes, &dirs)
            && let Ok(entry) = cached(&sha, size, blur, true, Reach::Natural, &dirs, &[])
            && entry.strip.is_some()
        {
            assert_caps(&entry);
        }
    }
}
