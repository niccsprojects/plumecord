use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use flate2::{Compress, Compression as Level, FlushCompress};
use plumecord_themes::store::{Dirs, MAX_IMAGE, StoreError, keep_image};
use plumecord_themes::theme::Fit;
use plumecord_themes::wallpaper::{
    BUCKET, DRAW_SIDE, Entry, ImageError, Kind, MAX_CACHE, MAX_SOURCE, Reach, bucket, cached,
    decodes, dimensions, enlarge, kept, load, prepare, sniff, soft, step_blur, tones, trim,
};
use proptest::prelude::*;
use tempfile::TempDir;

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

fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.max(1);
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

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

fn store(bytes: &[u8], dirs: &Dirs) -> String {
    keep_image(bytes, dirs).unwrap()
}

fn age(path: &Path, seconds_ago: u64) {
    File::options()
        .append(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(seconds_ago))
        .unwrap();
}

#[test]
fn only_known_image_types_pass() {
    for (bytes, kind) in [
        (&b"GIF89a\x10\x00\x10\x00\x80\x00\x00"[..], Kind::Gif),
        (&b"RIFF\x24\x00\x00\x00WEBPVP8 "[..], Kind::Webp),
    ] {
        assert_eq!(sniff(bytes), Some(kind));
        assert!(prepare(bytes, (512, 512), 0.0, 0).is_err());
    }
    let refused: [&[u8]; 6] = [
        b"BM\x36\x00\x00\x00\x00\x00\x00\x00\x36\x00",
        b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"/>",
        b"<?xml version=\"1.0\"?><svg/>",
        b"\x89PNG\r\n",
        b"\xff\xd8",
        b"",
    ];
    for bytes in refused {
        assert_eq!(sniff(bytes), None);
        assert_eq!(dimensions(bytes), Err(ImageError::Type));
        assert_eq!(prepare(bytes, (512, 512), 0.0, 0), Err(ImageError::Type));
    }
    let pixels = gradient(48, 32);
    let png = rgb_png(48, 32, &pixels);
    let jpeg = jpeg_of(48, 32, &pixels, false);
    let progressive = jpeg_of(48, 32, &pixels, true);
    assert_eq!(sniff(&png), Some(Kind::Png));
    assert_eq!(sniff(&jpeg), Some(Kind::Jpeg));
    for bytes in [&png, &jpeg, &progressive] {
        assert_eq!(dimensions(bytes), Ok((48, 32)));
        let prepared = prepare(bytes, (512, 512), 0.0, 0).unwrap();
        assert_eq!((prepared.width, prepared.height), (48, 32));
        assert_eq!(prepared.pixels.len(), 48 * 32 * 4);
        assert!(
            prepared
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[3] == 255)
        );
    }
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
fn a_large_picture_is_made_small_enough_to_keep() {
    let (_temp, dirs) = setup();
    let small = rgb_png(64, 64, &gradient(64, 64));
    assert_eq!(kept(small.clone()), Ok(small.clone()));
    let (width, height) = (3000_u32, 2000_u32);
    let large = rgb_png(width, height, &noise(3000 * 2000 * 3, 7));
    assert!(large.len() > MAX_IMAGE);
    assert_eq!(keep_image(&large, &dirs), Err(StoreError::ImageTooLarge));
    let kept_bytes = kept(large).unwrap();
    assert!(kept_bytes.len() <= MAX_IMAGE);
    let (wide, high) = dimensions(&kept_bytes).unwrap();
    assert!(wide < width && wide > width / 2);
    assert_eq!(wide / 3, high / 2);
    assert!(keep_image(&kept_bytes, &dirs).is_ok());
    let mut junk = vec![0; MAX_IMAGE + 1];
    assert_eq!(kept(junk.clone()), Err(ImageError::Type));
    junk.resize(MAX_SOURCE + 1, 0);
    junk[..33].copy_from_slice(&small[..33]);
    assert_eq!(kept(junk), Err(ImageError::TooLarge));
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

#[test]
fn truncated_images_are_refused() {
    let pixels = noise(64 * 48 * 3, 7);
    let png = rgb_png(64, 48, &pixels);
    let jpeg = jpeg_of(64, 48, &pixels, false);
    let progressive = jpeg_of(64, 48, &pixels, true);
    for bytes in [&png, &jpeg, &progressive] {
        assert!(prepare(bytes, (256, 256), 0.0, 0).is_ok());
        for cut in [
            10,
            30,
            bytes.len() / 3,
            bytes.len() / 2,
            bytes.len() * 3 / 4,
        ] {
            let result = prepare(&bytes[..cut], (256, 256), 0.0, 0);
            assert_eq!(result, Err(ImageError::Damaged), "cut at {cut}");
        }
    }
}

#[test]
fn buckets_round_up_and_cap() {
    assert_eq!(bucket((0, 0)), (BUCKET, BUCKET));
    assert_eq!(bucket((1, 1)), (256, 256));
    assert_eq!(bucket((256, 257)), (256, 512));
    assert_eq!(bucket((1000, 700)), (1024, 768));
    assert_eq!(bucket((1920, 1080)), (2048, 1280));
    assert_eq!(bucket((2560, 1440)), (2560, 1536));
    assert_eq!(bucket((3840, 2160)), (2560, 1536));
    assert_eq!(bucket((1440, 5000)), (768, 2560));
    assert_eq!(bucket((u32::MAX, 1)), (DRAW_SIDE, 256));
    assert_eq!(bucket((u32::MAX, u32::MAX)), (DRAW_SIDE, DRAW_SIDE));
    let big = rgb_png(3000, 2000, &gradient(3000, 2000));
    let prepared = prepare(&big, (1920, 1080), 0.0, 0).unwrap();
    assert_eq!((prepared.width, prepared.height), (2048, 1366));
    let small = prepare(&big, (500, 300), 0.0, 0).unwrap();
    assert_eq!((small.width, small.height), (768, 512));
    let tall = rgb_png(100, 8000, &gradient(100, 8000));
    let prepared = prepare(&tall, (2560, 1440), 0.0, 0).unwrap();
    assert_eq!((prepared.width, prepared.height), (32, 2560));
}

fn sized(sha: &str, window: (u32, u32), fit: Fit, dirs: &Dirs) -> (u32, u32) {
    let entry = cached(sha, window, 0, false, fit.into(), dirs, &[]).unwrap();
    (entry.width, entry.height)
}

#[test]
fn a_still_matches_the_windows_real_pixels() {
    let (_temp, dirs) = setup();
    let of =
        |width: u32, height: u32| store(&rgb_png(width, height, &gradient(width, height)), &dirs);
    let small = of(400, 300);
    assert_eq!(
        sized(&small, (1920, 1080), Fit::Contain, &dirs),
        (1440, 1080)
    );
    assert_eq!(sized(&small, (1920, 1080), Fit::Center, &dirs), (400, 300));
    assert_eq!(sized(&small, (320, 180), Fit::Center, &dirs), (400, 300));
    let blurred = cached(&small, (1920, 1080), 10, false, Reach::Cover, &dirs, &[]).unwrap();
    assert_eq!((blurred.width, blurred.height), (2048, 1536));
}

#[test]
fn a_picture_that_grows_past_twice_its_size_is_soft() {
    assert!(soft((400, 300), (1920, 1080)));
    assert!(soft((1000, 1000), (1920, 2400)));
    assert!(soft((1280, 720), (7680, 4320)));
    assert!(soft((2559, 1440), (5120, 1440)));
    assert!(!soft((2560, 1440), (5120, 1440)));
    assert!(!soft((1280, 720), (2560, 1440)));
    assert!(!soft((960, 540), (1920, 1080)));
}

#[test]
fn shrinking_weighs_every_source_pixel_by_its_share() {
    let ramp = [0, 51, 102, 153, 204, 255];
    let across: Vec<u8> = ramp.iter().flat_map(|value| [*value; 3]).collect();
    let small = |width: u32, height: u32, to: (u32, u32)| {
        let prepared = plumecord_themes::wallpaper::shrink(&across, 3, (width, height), to);
        prepared.chunks(3).map(|px| px[0]).collect::<Vec<_>>()
    };
    assert_eq!(small(6, 1, (4, 1)), [17, 85, 170, 238]);
    assert_eq!(small(1, 6, (1, 4)), [17, 85, 170, 238]);
    assert_eq!(small(6, 1, (3, 1)), [26, 128, 230]);
    assert_eq!(small(6, 1, (6, 1)), ramp);
    assert_eq!(small(6, 1, (1, 1)), [128]);
}

#[test]
fn small_pictures_grow_through_catmull_rom() {
    let flat = enlarge(&[90; 4 * 3 * 3], (4, 3), (40, 31));
    assert_eq!(flat.len(), 40 * 31 * 3);
    assert!(flat.iter().all(|value| *value == 90));
    let ramp: Vec<u8> = (0..12_u8).flat_map(|x| [x * 20; 3]).collect();
    let grown = enlarge(&ramp, (12, 1), (36, 1));
    for (x, px) in grown.as_chunks::<3>().0.iter().enumerate().take(32).skip(4) {
        let thrice = i32::from(px[0]) * 3;
        let exact = i32::try_from(x).unwrap() * 20 - 20;
        assert!((thrice - exact).abs() <= 3, "{x}");
    }
    assert!(
        grown
            .as_chunks::<3>()
            .0
            .windows(2)
            .all(|pair| pair[0][0] <= pair[1][0])
    );
    let edge: Vec<u8> = (0..12)
        .flat_map(|x| [if x < 6 { 100 } else { 200 }; 3])
        .collect();
    let grown = enlarge(&edge, (12, 1), (36, 1));
    let reds: Vec<u8> = grown.as_chunks::<3>().0.iter().map(|px| px[0]).collect();
    for source in 0..12 {
        assert_eq!(reds[source * 3 + 1], edge[source * 3], "{source}");
    }
    assert!(reds.iter().any(|value| *value < 100) && reds.iter().any(|value| *value > 200));
    assert!(reds.iter().all(|value| (90..=210).contains(value)));
    let dark = enlarge(&[0, 0, 0, 255, 255, 255], (2, 1), (9, 1));
    assert_eq!((dark[0], dark[8 * 3]), (0, 255));
    let tall = enlarge(&ramp, (1, 12), (1, 36));
    let wide = enlarge(&ramp, (12, 1), (36, 1));
    assert!(tall.iter().zip(&wide).all(|(a, b)| a.abs_diff(*b) <= 1));
}

#[test]
fn same_bucket_is_decoded_once() {
    let (_temp, dirs) = setup();
    let sha = store(&rgb_png(1200, 900, &gradient(1200, 900)), &dirs);
    let before = decodes();
    let first = cached(&sha, (1000, 700), 7, false, Reach::Natural, &dirs, &[]).unwrap();
    let second = cached(&sha, (1020, 760), 5, false, Reach::Natural, &dirs, &[]).unwrap();
    assert_eq!(decodes() - before, 1);
    assert_eq!(first, second);
    assert_eq!((first.width, first.height), (1024, 768));
    assert!(
        first
            .path
            .starts_with(dirs.home.join("plumecord-themes").join("cache"))
    );
    assert_eq!(
        first.path.file_name().unwrap().to_str().unwrap(),
        format!("{sha}-1024x768-b05-s2.png")
    );
    let other = cached(&sha, (2000, 1200), 5, false, Reach::Natural, &dirs, &[]).unwrap();
    assert_ne!(other.path, first.path);
    assert_eq!(decodes() - before, 2);
    assert_eq!(
        cached(
            &"0".repeat(64),
            (1000, 700),
            0,
            false,
            Reach::Natural,
            &dirs,
            &[]
        ),
        Err(ImageError::Missing)
    );
    assert_eq!(
        cached("../x", (1000, 700), 0, false, Reach::Natural, &dirs, &[]),
        Err(ImageError::Missing)
    );
    assert_eq!(step_blur(7), 5);
    assert_eq!(step_blur(8), 10);
    assert_eq!(step_blur(200), 40);
}

#[test]
fn damaged_cache_entry_is_rebuilt() {
    let (_temp, dirs) = setup();
    let sha = store(&rgb_png(300, 200, &noise(300 * 200 * 3, 3)), &dirs);
    let Entry { path, .. } =
        cached(&sha, (300, 200), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    let good = fs::read(&path).unwrap();
    let flip = |at: usize| {
        let mut bytes = good.clone();
        bytes[at] ^= 0x40;
        bytes
    };
    let mut appended = good.clone();
    appended.extend_from_slice(b"junk");
    let damages = [
        flip(0),
        flip(good.len() / 2),
        flip(good.len() - 30),
        flip(good.len() - 14),
        good[..good.len() - 1].to_vec(),
        good[..good.len() / 2].to_vec(),
        appended,
        Vec::new(),
    ];
    for damaged in damages {
        fs::write(&path, &damaged).unwrap();
        assert_eq!(load(&path), Err(ImageError::Damaged));
        let before = decodes();
        let entry = cached(&sha, (300, 200), 0, false, Reach::Natural, &dirs, &[]).unwrap();
        assert_eq!(decodes() - before, 1);
        assert_eq!(entry.path, path);
        assert_eq!(fs::read(&path).unwrap(), good);
    }
    fs::remove_file(&path).unwrap();
    assert_eq!(load(&path), Err(ImageError::Missing));
}

#[test]
fn cache_is_trimmed_oldest_first() {
    let (_temp, dirs) = setup();
    let sha = store(&rgb_png(900, 900, &noise(900 * 900 * 3, 11)), &dirs);
    let one = cached(&sha, (256, 256), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    let two = cached(&sha, (512, 512), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    let three = cached(&sha, (768, 768), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    let cache = dirs.home.join("plumecord-themes").join("cache");
    let other = cache.join("notes.bin");
    fs::write(&other, vec![1; 4096]).unwrap();
    let stale = cache.join(".old.png.1-1.tmp");
    fs::write(&stale, b"partial").unwrap();
    age(&stale, 7200);
    age(&one.path, 300);
    age(&two.path, 200);
    age(&three.path, 100);
    let before = decodes();
    assert_eq!(
        cached(&sha, (256, 256), 0, false, Reach::Natural, &dirs, &[]).unwrap(),
        one
    );
    assert_eq!(decodes(), before);
    let size = |entry: &Entry| fs::metadata(&entry.path).unwrap().len();
    trim(&dirs, size(&one) + size(&three), &[]);
    assert!(one.path.exists());
    assert!(!two.path.exists());
    assert!(three.path.exists());
    assert!(other.exists());
    assert!(!stale.exists());
    trim(&dirs, size(&one), &[]);
    assert!(one.path.exists());
    assert!(!three.path.exists());
    trim(&dirs, MAX_CACHE, &[]);
    assert!(one.path.exists());
    trim(&dirs, 0, &[]);
    assert!(!one.path.exists());
    assert!(other.exists());
}

#[test]
fn live_entries_are_never_trimmed() {
    let (_temp, dirs) = setup();
    let sha = store(&rgb_png(900, 900, &noise(900 * 900 * 3, 13)), &dirs);
    let shown = cached(&sha, (256, 256), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    let fading = cached(&sha, (512, 512), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    let idle = cached(&sha, (768, 768), 0, false, Reach::Natural, &dirs, &[]).unwrap();
    age(&shown.path, 300);
    age(&fading.path, 200);
    age(&idle.path, 100);
    trim(&dirs, 0, &[shown.path.clone(), fading.path.clone()]);
    assert!(shown.path.exists() && fading.path.exists());
    assert!(!idle.path.exists());
}

#[test]
fn blur_and_dim_zero_change_nothing() {
    let pixels = noise(40 * 30 * 3, 5);
    let png = rgb_png(40, 30, &pixels);
    let prepared = prepare(&png, (40, 30), 0.0, 0).unwrap();
    assert_eq!((prepared.width, prepared.height), (40, 30));
    let expected: Vec<u8> = pixels
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[red, green, blue]| [red, green, blue, 255])
        .collect();
    assert_eq!(prepared.pixels, expected);

    let blurred = prepare(&png, (40, 30), 0.0, 5).unwrap();
    assert_ne!(blurred.pixels, expected);
    let flat: Vec<u8> = [90, 160, 240].repeat(40 * 30);
    let flat_png = rgb_png(40, 30, &flat);
    let flat_blurred = prepare(&flat_png, (40, 30), 0.0, 40).unwrap();
    assert!(
        flat_blurred
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [90, 160, 240, 255])
    );

    let rgba: Vec<u8> = [200, 100, 50, 128].repeat(8 * 8);
    let translucent = png_of(8, 8, png::ColorType::Rgba, &rgba);
    let flattened = prepare(&translucent, (8, 8), 0.0, 0).unwrap();
    assert!(
        flattened
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [100, 50, 25, 255])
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

#[test]
fn tones_are_the_dark_and_bright_parts_of_the_picture() {
    let (_temp, dirs) = setup();
    let (width, height) = (640_u32, 360_u32);
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let value = match (x, y) {
                (0..=3, 0..=3) => 255,
                (0..200, _) => 10,
                (200..440, _) => 90,
                _ => 200,
            };
            pixels.extend([value; 3]);
        }
    }
    let sha = store(&rgb_png(width, height, &pixels), &dirs);
    let tones = tones(&sha, &dirs, &[]).unwrap();
    assert_eq!((tones.dark.r, tones.bright.r), (10, 200));
    assert_eq!(
        plumecord_themes::wallpaper::tones(&"0".repeat(64), &dirs, &[]),
        None
    );
}
