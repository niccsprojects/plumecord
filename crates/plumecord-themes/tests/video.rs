use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use plumecord_themes::video::{MAX_VIDEO_SIDE, VideoError, allowed, collect, probe};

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
