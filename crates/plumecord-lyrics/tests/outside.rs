use std::time::Duration;

use plumecord_lyrics::{Asked, Cache, Credit, File, Found, Origin, Shape, Trouble, find};

fn file(shape: Shape, text: String) -> File {
    File {
        origin: Origin::Lrclib,
        shape,
        credit: Credit::default(),
        text,
        shift: 0,
        moved: Vec::new(),
    }
}

#[test]
fn a_hostile_file_neither_crashes_nor_grows() {
    let deep = "<a>".repeat(200_000);
    let many = "<p begin=\"1\" end=\"2\">x</p>".repeat(30_000);
    let units = "<span begin=\"1\">x</span>".repeat(20_000);
    let bomb = "<!DOCTYPE t [<!ENTITY a \"aaaaaaaaaa\">]><tt><p begin=\"1\">&a;</p></tt>";
    let words = "  - text: x\n    start_ms: 1\n".repeat(30_000);
    let head = "version: '1.0'\nlines:\n";
    let texts = [
        String::new(),
        "<".repeat(100_000),
        "[".repeat(100_000),
        "&".repeat(100_000),
        "\u{1F600}[99:99.99]<00:00.00>\0".repeat(20_000),
        "[999:59.999]x\n".repeat(60_000),
        "[00:01.00]".repeat(90_000) + "x",
        "[00:01.00]".to_owned() + &"<00:01.00>x".repeat(80_000),
        "[00:01.00]".repeat(2_000) + &format!("<00:01.00>{}", "\u{1F600}".repeat(500)).repeat(300),
        deep,
        format!("<tt>{many}</tt>"),
        format!("<tt><p begin=\"1\" end=\"2\">{units}</p></tt>"),
        bomb.to_owned(),
        "<tt><p begin=\"-1\" end=\"1e300\">x</p><p begin=\"NaN\">y</p></tt>".to_owned(),
        "<p begin=\"1\" end='".to_owned(),
        format!(
            "<tt><transliteration>{}</transliteration><p key=\"L\" begin=\"1\" end=\"2\">x</p></tt>",
            format!("<text for=\"L\">{}</text>", "a ".repeat(900)).repeat(500)
        ),
        "<tt><p begin=\"1\">&#xD800;&#x110000;&#0;</p></tt>".to_owned(),
        format!("{head}- text: &a [*a, *a]\n  start_ms: 1\n"),
        format!("{head}- text: x\n  start_ms: 99999999999999999999\n"),
        format!("{head}- text: \"\\u12\"\n  start_ms: 1\n"),
        format!("{head}- text: x\n  start_ms: 4294967295\n  end_ms: 4294967295\n"),
        format!("{head}- text: x\n  words:\n{words}"),
        format!(
            "{head}- text: x\n  words:\n  - text: a\n    start_ms: 1\n    end_ms: 4294967295\n  - text: b\n    start_ms: 2\n"
        ),
        format!("{head}{}", "- text: x\n  start_ms: 1\n".repeat(30_000)),
        "x".repeat(3 << 20),
    ];
    for text in texts {
        for shape in [Shape::Ttml, Shape::Lyricsfile, Shape::Lrc, Shape::Plain] {
            let Some(lyrics) = file(shape, text.clone()).read() else {
                continue;
            };
            assert!(lyrics.lines.len() <= 2_000);
            let units = lyrics.lines.iter().flat_map(|line| &line.units);
            assert!(units.map(|unit| unit.text.len()).sum::<usize>() <= 1 << 20);
            for line in &lyrics.lines {
                assert!(line.units.len() <= 300 && line.start <= line.end);
                assert!(line.units.iter().all(|unit| unit.text.len() <= 2_000));
            }
            let page = plumecord_lyrics::Page::new(&lyrics);
            let mut at = 0;
            while let Some(next) = page.changes(at) {
                assert!(next > at && page.stands(next) < page.rows().len());
                at = next;
            }
        }
    }
}

#[test]
fn only_four_things_leave_and_the_folder_names_no_song() {
    let song = Asked {
        title: "A Song & More".to_owned(),
        artist: "Somebody".to_owned(),
        album: "An Album".to_owned(),
        length: Duration::from_millis(200_400),
    };
    let mut asked = Vec::new();
    let mut web = |url: &str| -> Result<Option<Vec<u8>>, Trouble> {
        asked.push(url.to_owned());
        Ok(None)
    };
    assert_eq!(find(&song, b"", &mut web), Ok((Found::Nothing, false)));
    let who = "track_name=A%20Song%20%26%20More&artist_name=Somebody";
    assert_eq!(
        asked,
        [
            format!("https://lrclib.net/api/get?{who}&album_name=An%20Album&duration=200"),
            format!("https://lrclib.net/api/search?{who}"),
        ]
    );

    let folder = tempfile::tempdir().unwrap();
    let cache = Cache::new(folder.path().join("lyrics"));
    let found = Found::Words(file(Shape::Plain, "words".to_owned()));
    cache.keep(&song, &found, false).unwrap();
    assert_eq!(cache.get(&song).map(|kept| kept.found), Some(found));
    for entry in std::fs::read_dir(folder.path().join("lyrics")).unwrap() {
        let path = entry.unwrap().path();
        let held = path.display().to_string() + &std::fs::read_to_string(&path).unwrap();
        assert!(!held.contains("Song") && !held.contains("Somebody"));
    }
    cache.clear().unwrap();
    assert!(cache.get(&song).is_none());
}
