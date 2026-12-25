use std::fs;
use std::io::Cursor;
use std::process::Command;
use std::time::{Duration, Instant};

use plumecord_themes::store::MAX_IMAGE;
use plumecord_themes::video::{
    DARK, MAX_VIDEO_SIDE, Pick, VideoError, allowed, collect, fit, luma, measure, moments, probe,
    still,
};

fn bx(kind: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len() + 8)
        .unwrap()
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn trak(handler: &[u8], size: (u32, u32), v1: bool) -> Vec<u8> {
    let mut tkhd = vec![u8::from(v1), 0, 0, 3];
    tkhd.resize(if v1 { 36 } else { 24 } + 52, 0);
    tkhd.extend_from_slice(&(size.0 << 16).to_be_bytes());
    tkhd.extend_from_slice(&(size.1 << 16).to_be_bytes());
    let mut hdlr = vec![0; 8];
    hdlr.extend_from_slice(handler);
    hdlr.extend_from_slice(&[0; 13]);
    let mdia = bx(b"mdia", &bx(b"hdlr", &hdlr));
    bx(b"trak", &[bx(b"tkhd", &tkhd), mdia].concat())
}

fn mp4(brand: &[u8], size: (u32, u32), moov_last: bool, v1: bool) -> Vec<u8> {
    let ftyp = bx(b"ftyp", &[brand, &[0, 0, 2, 0], b"mp41"].concat());
    let moov = bx(
        b"moov",
        &[
            bx(b"mvhd", &[0; 100]),
            trak(b"soun", (0, 0), false),
            trak(b"vide", size, v1),
        ]
        .concat(),
    );
    let mdat = bx(b"mdat", &[7; 64]);
    if moov_last {
        [ftyp, mdat, moov].concat()
    } else {
        [ftyp, moov, mdat].concat()
    }
}

fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x80 | u8::try_from(body.len()).unwrap());
    out.extend_from_slice(body);
    out
}

fn webm(doc: &[u8], size: (u16, u16)) -> Vec<u8> {
    let header = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], doc));
    let audio = el(&[0xAE], &el(&[0x83], &[2]));
    let video = el(
        &[0xAE],
        &[
            el(&[0x83], &[1]),
            el(
                &[0xE0],
                &[
                    el(&[0xB0], &size.0.to_be_bytes()),
                    el(&[0xBA], &size.1.to_be_bytes()),
                ]
                .concat(),
            ),
        ]
        .concat(),
    );
    let segment = [
        vec![
            0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ],
        el(&[0x15, 0x49, 0xA9, 0x66], &[0; 20]),
        el(&[0x16, 0x54, 0xAE, 0x6B], &[audio, video].concat()),
        el(&[0x1F, 0x43, 0xB6, 0x75], &[0; 30]),
    ]
    .concat();
    [header, segment].concat()
}

fn size_of(bytes: &[u8]) -> Result<(u32, u32), VideoError> {
    measure(&mut Cursor::new(bytes), bytes.len() as u64)
}

#[test]
fn mp4_headers_give_the_video_track_size() {
    for moov_last in [false, true] {
        for v1 in [false, true] {
            assert_eq!(
                size_of(&mp4(b"isom", (3840, 2160), moov_last, v1)),
                Ok((3840, 2160)),
                "moov last {moov_last}, v1 {v1}"
            );
        }
    }
    assert_eq!(
        size_of(&mp4(b"mp42", (1920, 1080), true, false)),
        Ok((1920, 1080))
    );
    assert_eq!(
        size_of(&mp4(b"qt  ", (1920, 1080), false, false)),
        Ok((1920, 1080))
    );
    let mut quicktime = mp4(b"qt  ", (1920, 1080), false, false);
    quicktime[16..20].copy_from_slice(b"qt  ");
    assert_eq!(size_of(&quicktime), Err(VideoError::Type));
    let mut truncated = mp4(b"isom", (1920, 1080), true, false);
    truncated.truncate(truncated.len() - 30);
    assert_eq!(size_of(&truncated), Err(VideoError::Type));
}

#[test]
fn webm_headers_give_the_video_track_size() {
    assert_eq!(size_of(&webm(b"webm", (2560, 1440))), Ok((2560, 1440)));
    assert_eq!(
        size_of(&webm(b"matroska", (2560, 1440))),
        Err(VideoError::Type)
    );
    let mut junk = webm(b"webm", (2560, 1440));
    junk.truncate(40);
    assert_eq!(size_of(&junk), Err(VideoError::Type));
    for junk in [
        &b""[..],
        b"GIF89a",
        b"\x89PNG\r\n\x1a\n\0\0\0\0",
        &[0xff; 64],
    ] {
        assert_eq!(size_of(junk), Err(VideoError::Type));
    }
}

#[test]
fn videos_past_the_caps_are_refused_before_decoding() {
    let temp = tempfile::tempdir().unwrap();
    let path = |name: &str, bytes: &[u8]| {
        let path = temp.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    assert_eq!(
        probe(&path("ok.mp4", &mp4(b"isom", (3840, 2160), true, false))),
        Ok((3840, 2160))
    );
    for size in [
        (MAX_VIDEO_SIDE + 1, 1080),
        (1080, MAX_VIDEO_SIDE + 1),
        (4096, 4096),
    ] {
        let file = path("big.mp4", &mp4(b"isom", size, false, false));
        assert_eq!(probe(&file), Err(VideoError::TooWide), "{size:?}");
    }
    for size in [(0, 0), (0, 1080), (1920, 0)] {
        let file = path("empty.mp4", &mp4(b"isom", size, false, false));
        assert_eq!(probe(&file), Err(VideoError::Type), "{size:?}");
    }
    assert_eq!(
        probe(&path("fake.mp4", b"not a video at all")),
        Err(VideoError::Type)
    );
    assert_eq!(
        probe(&temp.path().join("gone.mp4")),
        Err(VideoError::Missing)
    );
    assert_eq!(probe(temp.path()), Err(VideoError::Missing));
    assert!(allowed((4096, 2304)) && allowed((2160, 3840)));
    assert!(!allowed((4096, 2305)));
}

#[cfg(windows)]
#[test]
fn a_video_that_is_only_in_the_cloud_is_told_from_a_missing_one() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("cloud.mp4");
    std::fs::write(&file, mp4(b"isom", (320, 180), false, false)).unwrap();
    assert_eq!(probe(&file), Ok((320, 180)));
    let marked = Command::new("attrib").arg("+O").arg(&file).status();
    assert!(marked.is_ok_and(|status| status.success()));
    assert_eq!(probe(&file), Err(VideoError::InCloud));
}

#[test]
fn the_still_is_taken_about_a_tenth_in() {
    assert_eq!(moments(Some(1000)), vec![100, 250, 400, 550, 700]);
    assert_eq!(moments(Some(0)), vec![0]);
    assert_eq!(moments(None), vec![0]);
}

#[test]
fn near_black_frames_are_skipped_for_the_first_bright_one() {
    let mut pick = Pick::default();
    assert!(pick.offer(0, 3));
    assert!(!pick.done());
    assert!(!pick.offer(1, 2));
    assert!(pick.offer(2, 90));
    assert!(pick.done());
    assert!(!pick.offer(3, 200));
    assert_eq!(pick.chosen(), Some(2));

    let mut first = Pick::default();
    assert!(first.offer(0, DARK));
    assert!(first.done());
    assert_eq!(first.chosen(), Some(0));

    let mut dark = Pick::default();
    for (at, value) in [5, 12, 4, 0].into_iter().enumerate() {
        dark.offer(at, value);
    }
    assert!(!dark.done());
    assert_eq!(dark.chosen(), Some(1));
    assert_eq!(Pick::default().chosen(), None);
}

#[test]
fn brightness_is_read_from_bgra() {
    let frame = |pixel: [u8; 4]| pixel.repeat(64 * 36);
    assert_eq!(luma(&frame([0, 0, 0, 255]), 64, 36), 0);
    assert_eq!(luma(&frame([255, 255, 255, 255]), 64, 36), 255);
    let green = luma(&frame([0, 255, 0, 255]), 64, 36);
    let blue = luma(&frame([255, 0, 0, 255]), 64, 36);
    assert!(green > 150 && blue < 30, "{green} {blue}");
    assert_eq!(luma(&[], 64, 36), 0);
}

#[test]
fn a_4k_frame_becomes_a_sharp_still_inside_the_intake_caps() {
    assert_eq!(fit((3840, 2160), 2560), (2560, 1440));
    assert_eq!(fit((2160, 3840), 2560), (1440, 2560));
    assert_eq!(fit((1920, 1080), 2560), (1920, 1080));
    let (width, height) = (3840_u32, 2160_u32);
    let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let red = u8::try_from(x * 255 / width).unwrap();
            let blue = u8::try_from(y * 255 / height).unwrap();
            bgra.extend_from_slice(&[blue, 40, red, 255]);
        }
    }
    let png = still(&bgra, width, height).unwrap();
    assert!(png.len() <= MAX_IMAGE);
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (width, height));
    let at = |x: usize, y: usize| &pixels[(y * 3840 + x) * 3..(y * 3840 + x) * 3 + 3];
    assert!(at(3839, 0)[0] > 240 && at(3839, 0)[2] < 10);
    assert!(at(0, 2159)[2] > 240 && at(0, 2159)[0] < 10);
    assert_eq!(at(0, 0)[1], 40);
    assert_eq!(still(&bgra[4..], width, height), Err(VideoError::Failed));
    assert_eq!(still(&[], 5000, 100), Err(VideoError::TooWide));
}

fn shell(script: &str) -> Command {
    if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", script]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }
}

#[test]
fn a_helper_that_hangs_is_ended_at_the_timeout() {
    let mut hang = if cfg!(windows) {
        let mut command = Command::new("ping");
        command.args(["-n", "30", "127.0.0.1"]);
        command
    } else {
        let mut command = Command::new("sleep");
        command.arg("30");
        command
    };
    hang.current_dir(std::env::temp_dir());
    let started = Instant::now();
    assert_eq!(
        collect(hang, Duration::from_millis(300), 1024),
        Err(VideoError::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn the_helpers_refusals_and_output_are_read_back() {
    let long = Duration::from_secs(120);
    for error in [
        VideoError::TooWide,
        VideoError::Codec,
        VideoError::Type,
        VideoError::Missing,
        VideoError::Hevc,
        VideoError::Av1,
        VideoError::NoMedia,
        VideoError::InCloud,
        VideoError::Heavy,
    ] {
        let script = format!("exit {}", error.code());
        assert_eq!(collect(shell(&script), long, 1024), Err(error));
    }
    assert_eq!(
        collect(shell("exit 1"), long, 1024),
        Err(VideoError::Failed)
    );
    assert_eq!(
        collect(shell("exit 0"), long, 1024),
        Err(VideoError::Failed)
    );
    assert_eq!(
        collect(shell("echo still"), long, 1024).unwrap()[..5],
        *b"still"
    );
    assert_eq!(
        collect(shell("echo still"), long, 3),
        Err(VideoError::TooLarge)
    );
    for code in 0..25 {
        assert_eq!(
            VideoError::from_code(VideoError::from_code(code).code()),
            VideoError::from_code(code)
        );
    }
}
