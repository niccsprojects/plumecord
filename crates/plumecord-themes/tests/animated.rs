use std::borrow::Cow;
use std::fs;

use plumecord_themes::store::{Dirs, keep_image};
use plumecord_themes::wallpaper::{Entry, ImageError, Reach, cached, dimensions};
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
