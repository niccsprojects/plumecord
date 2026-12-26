use std::time::{Duration, Instant};

use flate2::{Compress, Compression as Level, FlushCompress};
use plumecord_themes::wallpaper::{DRAW_SIDE, ImageError, decodes, dimensions, prepare, sniff};
use proptest::prelude::*;

fn gradient(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                [
                    u8::try_from(x * 255 / width.max(2)).unwrap(),
                    u8::try_from(y * 255 / height.max(2)).unwrap(),
                    128,
                ]
            })
        })
        .collect()
}

fn png_of(width: u32, height: u32, color: png::ColorType, pixels: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    bytes
}

fn rgb_png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    png_of(width, height, png::ColorType::Rgb, pixels)
}

fn jpeg_of(width: u32, height: u32, pixels: &[u8], progressive: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, 85);
    encoder.set_progressive(progressive);
    encoder
        .encode(
            pixels,
            u16::try_from(width).unwrap(),
            u16::try_from(height).unwrap(),
            jpeg_encoder::ColorType::Rgb,
        )
        .unwrap();
    bytes
}

fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut crc = crc32fast::Hasher::new();
    crc.update(&kind);
    crc.update(data);
    let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.finalize().to_be_bytes());
    out
}

fn png_from_chunks(width: u32, height: u32, chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut header = width.to_be_bytes().to_vec();
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend(chunk(*b"IHDR", &header));
    for item in chunks {
        bytes.extend_from_slice(item);
    }
    bytes.extend(chunk(*b"IEND", &[]));
    bytes
}

fn zero_bomb(inflated_mib: usize) -> Vec<u8> {
    let block_mib = 8;
    let zeros = vec![0_u8; block_mib << 20];
    let mut compress = Compress::new(Level::fast(), false);
    let mut block = Vec::with_capacity(1 << 20);
    compress
        .compress_vec(&zeros, &mut block, FlushCompress::Sync)
        .unwrap();
    assert_eq!(compress.total_in(), zeros.len() as u64);
    let mut stream = vec![0x78, 0x01];
    for _ in 0..inflated_mib / block_mib {
        stream.extend_from_slice(&block);
    }
    stream.extend_from_slice(&[0x03, 0x00, 0, 0, 0, 1]);
    stream
}

fn sof_patched(jpeg: &[u8], width: u16, height: u16) -> Vec<u8> {
    let mut bytes = jpeg.to_vec();
    let at = bytes
        .windows(2)
        .position(|pair| pair[0] == 0xff && matches!(pair[1], 0xc0 | 0xc2))
        .unwrap();
    bytes[at + 5..at + 7].copy_from_slice(&height.to_be_bytes());
    bytes[at + 7..at + 9].copy_from_slice(&width.to_be_bytes());
    bytes
}

#[test]
fn dimension_bomb_is_refused_before_decoding() {
    let before = decodes();
    let idat = chunk(*b"IDAT", &[0x78, 0x01, 0x03, 0x00, 0, 0, 0, 1]);
    let wide = png_from_chunks(60_000, 60_000, std::slice::from_ref(&idat));
    assert_eq!(dimensions(&wide), Err(ImageError::TooWide));
    assert_eq!(
        prepare(&wide, (2560, 1440), 0.0, 0),
        Err(ImageError::TooWide)
    );
    let many = png_from_chunks(5000, 5000, std::slice::from_ref(&idat));
    assert_eq!(dimensions(&many), Err(ImageError::TooLarge));
    assert_eq!(
        prepare(&many, (2560, 1440), 0.0, 0),
        Err(ImageError::TooLarge)
    );
    let huge = png_from_chunks(u32::MAX, u32::MAX, std::slice::from_ref(&idat));
    assert_eq!(
        prepare(&huge, (2560, 1440), 0.0, 0),
        Err(ImageError::TooWide)
    );
    let empty = png_from_chunks(0, 10, std::slice::from_ref(&idat));
    assert_eq!(
        prepare(&empty, (2560, 1440), 0.0, 0),
        Err(ImageError::Damaged)
    );

    let jpeg = jpeg_of(16, 16, &gradient(16, 16), false);
    let wide = sof_patched(&jpeg, 60_000, 60_000);
    assert_eq!(dimensions(&wide), Err(ImageError::TooWide));
    assert_eq!(
        prepare(&wide, (2560, 1440), 0.0, 0),
        Err(ImageError::TooWide)
    );
    let many = sof_patched(&jpeg, 6000, 6000);
    assert_eq!(
        prepare(&many, (2560, 1440), 0.0, 0),
        Err(ImageError::TooLarge)
    );
    let deferred = sof_patched(&jpeg, 16, 0);
    assert_eq!(
        prepare(&deferred, (2560, 1440), 0.0, 0),
        Err(ImageError::Damaged)
    );
    assert_eq!(decodes(), before);
}

#[test]
fn inflation_is_capped() {
    let bomb = zero_bomb(1024);
    let file = png_from_chunks(16, 16, &[chunk(*b"IDAT", &bomb)]);
    assert!(file.len() < 12 << 20);
    let started = Instant::now();
    match prepare(&file, (256, 256), 0.0, 0) {
        Ok(prepared) => {
            assert_eq!((prepared.width, prepared.height), (16, 16));
            assert!(
                prepared
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|px| *px == [0, 0, 0, 255])
            );
        }
        Err(error) => assert_eq!(error, ImageError::Damaged),
    }
    assert!(started.elapsed() < Duration::from_secs(20));

    let mut text = b"Comment\0\0".to_vec();
    text.extend_from_slice(&zero_bomb(1024));
    let pixels = gradient(16, 16);
    let mut good = Vec::with_capacity(1 << 16);
    let mut compress = Compress::new(Level::fast(), true);
    let raw: Vec<u8> = pixels
        .as_chunks::<48>()
        .0
        .iter()
        .flat_map(|row| std::iter::once(0).chain(row.iter().copied()))
        .collect();
    compress
        .compress_vec(&raw, &mut good, FlushCompress::Finish)
        .unwrap();
    let with_text = png_from_chunks(16, 16, &[chunk(*b"zTXt", &text), chunk(*b"IDAT", &good)]);
    let prepared = prepare(&with_text, (256, 256), 0.0, 0).unwrap();
    assert_eq!(prepared.pixels[..3], pixels[..3]);

    let short = png_from_chunks(4800, 5000, &[chunk(*b"IDAT", &good)]);
    assert_eq!(dimensions(&short), Ok((4800, 5000)));
    assert_eq!(
        prepare(&short, (2560, 1440), 0.0, 0),
        Err(ImageError::Damaged)
    );
}

fn mutate(base: &[u8], edits: &[(usize, u8)], cut: usize) -> Vec<u8> {
    let mut bytes = base.to_vec();
    for &(at, value) in edits {
        let len = bytes.len();
        bytes[at % len] ^= value;
    }
    bytes.truncate(bytes.len() - cut % bytes.len());
    bytes
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn prepare_never_panics(
        raw in proptest::collection::vec(any::<u8>(), 0..2048),
        prefix in 0_u8..3,
        edits in proptest::collection::vec((any::<usize>(), 1_u8..), 0..12),
        cut in any::<usize>(),
        size in (any::<u32>(), any::<u32>()),
        dim in any::<f32>(),
        blur in any::<u8>(),
    ) {
        let pixels = gradient(24, 16);
        let valid = [
            rgb_png(24, 16, &pixels),
            png_of(4, 4, png::ColorType::Rgba, &[7; 64]),
            jpeg_of(24, 16, &pixels, false),
            jpeg_of(24, 16, &pixels, true),
        ];
        let mut arbitrary = match prefix {
            0 => b"\x89PNG\r\n\x1a\n".to_vec(),
            1 => vec![0xff, 0xd8, 0xff],
            _ => Vec::new(),
        };
        arbitrary.extend_from_slice(&raw);
        let _ = dimensions(&arbitrary);
        let _ = prepare(&arbitrary, size, dim, blur);
        for base in &valid {
            let bytes = mutate(base, &edits, cut);
            let _ = sniff(&bytes);
            let _ = dimensions(&bytes);
            if let Ok(prepared) = prepare(&bytes, size, dim, blur) {
                prop_assert_eq!(
                    prepared.pixels.len(),
                    prepared.width as usize * prepared.height as usize * 4
                );
                prop_assert!(prepared.width.max(prepared.height) <= DRAW_SIDE);
            }
        }
    }
}
