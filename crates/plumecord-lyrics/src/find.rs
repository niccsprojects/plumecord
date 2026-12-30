use std::fmt::Write as _;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agree::{self, Version};
use crate::same::Wanted;
use crate::{Credit, LONGEST_FILE, Lyrics, Timing, lrc, lyricsfile, ttml};

pub const LIST: &str =
    "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/metadata/raw-lyrics-index.jsonl";
const FILES: &str = "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/raw-lyrics/";
const PAGE: &str = "https://github.com/amll-dev/amll-ttml-db/blob/main/raw-lyrics/";
const LRCLIB: &str = "https://lrclib.net";
const OVERHANG: u32 = 2_000;
const LENGTHS: std::ops::RangeInclusive<u64> = 1..=3_600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    Busy(Duration),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Amll,
    Lrclib,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Ttml,
    Lyricsfile,
    Lrc,
    Plain,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub origin: Origin,
    pub shape: Shape,
    pub credit: Credit,
    pub text: String,
    #[serde(default)]
    pub shift: i32,
    #[serde(default)]
    pub moved: Vec<(u32, i32)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Found {
    Words(File),
    Wordless,
    Nothing,
}

pub type Web<'a> = dyn FnMut(&str) -> Result<Option<Vec<u8>>, Trouble> + 'a;

impl File {
    #[must_use]
    pub fn read(&self) -> Option<Lyrics> {
        if self.text.len() > LONGEST_FILE {
            return None;
        }
        let lyrics = match self.shape {
            Shape::Ttml => ttml::read(&self.text),
            Shape::Lyricsfile => lyricsfile::read(&self.text),
            Shape::Lrc => lrc::read(&self.text),
            Shape::Plain => {
                Some(Lyrics::whole(&self.text)).filter(|lyrics| !lyrics.lines.is_empty())
            }
        };
        lyrics.map(|lyrics| lyrics.moved(&self.moved).shifted(self.shift))
    }
}

impl Asked {
    fn millis(&self) -> u32 {
        u32::try_from(self.length.as_millis()).unwrap_or(u32::MAX)
    }

    fn seconds(&self) -> u64 {
        (self.length + Duration::from_millis(500)).as_secs()
    }

    pub(crate) fn key(&self) -> String {
        use crate::same::fold;
        format!(
            "{}\n{}\n{}\n{}",
            fold(&self.title),
            fold(&self.artist),
            fold(&self.album),
            self.seconds()
        )
    }
}

fn written(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[derive(Deserialize)]
struct Listed {
    #[serde(default)]
    metadata: Vec<(String, Vec<String>)>,
    #[serde(rename = "rawLyricFile", default)]
    file: String,
}

impl Listed {
    fn all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> {
        self.metadata
            .iter()
            .filter(move |(name, _)| name == key)
            .flat_map(|(_, values)| values)
            .map(String::as_str)
    }

    fn sound(&self) -> bool {
        let name = self.file.strip_suffix(".ttml").unwrap_or_default();
        !name.is_empty()
            && name.len() < 128
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    }
}

fn amll(
    song: &Asked,
    wanted: &Wanted,
    list: &[u8],
    web: &mut Web<'_>,
) -> Result<Option<File>, Trouble> {
    let listed = list
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Listed>(line).ok())
        .filter(|listed| {
            listed.sound()
                && listed.all("musicName").any(|name| wanted.title(name))
                && wanted.artist(listed.all("artists"))
        })
        .collect::<Vec<_>>();
    for listed in listed.iter().rev().take(2) {
        let Some(body) = web(&format!("{FILES}{}", listed.file))? else {
            continue;
        };
        let Ok(text) = String::from_utf8(body) else {
            continue;
        };
        let name = listed.all("ttmlAuthorGithubLogin").next().map_or_else(
            || "AMLL".to_owned(),
            |author| format!("AMLL, {}", crate::clean(author)),
        );
        let file = File {
            origin: Origin::Amll,
            shape: Shape::Ttml,
            credit: Credit {
                name,
                link: format!("{PAGE}{}", listed.file),
            },
            text,
            shift: 0,
            moved: Vec::new(),
        };
        let fits = file.read().is_some_and(|lyrics| {
            lyrics.timing != Timing::None
                && lyrics.end() <= song.millis().saturating_add(OVERHANG)
                && lyrics.end() >= song.millis() / 2
        });
        if fits {
            return Ok(Some(file));
        }
    }
    Ok(None)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    id: u64,
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
    lyricsfile: Option<String>,
}

impl Record {
    fn length(&self) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a float turned into a whole number is held inside its range"
        )]
        let length = (self.duration.unwrap_or_default() * 1_000.0) as u32;
        length
    }

    fn named(&self, wanted: &Wanted) -> bool {
        self.track_name
            .as_deref()
            .zip(self.artist_name.as_deref())
            .is_some_and(|(title, artist)| wanted.named(title, artist))
    }

    fn right(&self, wanted: &Wanted) -> bool {
        wanted.close(self.length()) && self.named(wanted)
    }

    fn version(self) -> Option<Version> {
        let length = self.length();
        let credit = Credit {
            name: "LRCLIB".to_owned(),
            link: format!("{LRCLIB}/tracks/{}", self.id),
        };
        [
            (Shape::Lyricsfile, self.lyricsfile),
            (Shape::Lrc, self.synced_lyrics),
            (Shape::Plain, self.plain_lyrics),
        ]
        .into_iter()
        .filter_map(|(shape, text)| {
            let file = File {
                origin: Origin::Lrclib,
                shape,
                credit: credit.clone(),
                text: text?,
                shift: 0,
                moved: Vec::new(),
            };
            Some(Version::new(file, length))
        })
        .flatten()
        .reduce(|best, next| {
            if next.timing > best.timing {
                next
            } else {
                best
            }
        })
    }
}

fn both(song: &Asked) -> String {
    format!(
        "track_name={}&artist_name={}",
        written(&song.title),
        written(&song.artist)
    )
}

fn search(
    song: &Asked,
    wanted: &Wanted,
    web: &mut Web<'_>,
) -> Result<impl Iterator<Item = Record>, Trouble> {
    let body = web(&format!("{LRCLIB}/api/search?{}", both(song)))?;
    let all = body.and_then(|body| serde_json::from_slice::<Vec<Record>>(&body).ok());
    let named = |other: &Record| other.named(wanted);
    Ok(all.unwrap_or_default().into_iter().filter(named))
}

fn compared(song: &Asked, wanted: &Wanted, mut file: File, web: &mut Web<'_>) -> (Found, bool) {
    let others = search(song, wanted, web)
        .map(|others| others.filter_map(Record::version).collect::<Vec<_>>());
    if let Ok(others) = &others {
        agree::set_right(&mut file, others, wanted);
    }
    (Found::Words(file), others.is_err())
}

fn lrclib(song: &Asked, wanted: &Wanted, web: &mut Web<'_>) -> Result<(Found, bool), Trouble> {
    let mut asks = both(song);
    if !song.album.is_empty() {
        let _ = write!(asks, "&album_name={}", written(&song.album));
    }
    let _ = write!(asks, "&duration={}", song.seconds());
    let direct = web(&format!("{LRCLIB}/api/get?{asks}"))?
        .and_then(|body| serde_json::from_slice::<Record>(&body).ok())
        .filter(|record| record.right(wanted));
    if direct.as_ref().is_some_and(|record| record.instrumental) {
        return Ok((Found::Wordless, false));
    }
    let first = direct.as_ref().map(|record| record.id);
    let (others, left_out) = match search(song, wanted, web) {
        Err(trouble) if direct.is_none() => return Err(trouble),
        Err(_) => (Vec::new(), true),
        Ok(others) => {
            let others = others.filter(|other| Some(other.id) != first);
            (others.collect::<Vec<_>>(), false)
        }
    };
    let wordless = direct.is_none()
        && others
            .iter()
            .filter(|other| other.right(wanted))
            .min_by_key(|other| wanted.far(other.length()))
            .is_some_and(|other| other.instrumental);
    if wordless {
        return Ok((Found::Wordless, false));
    }
    let mut versions = Vec::new();
    if let Some(mut version) = direct.and_then(Record::version) {
        version.direct = true;
        versions.push(version);
    }
    versions.extend(others.into_iter().filter_map(Record::version));
    let found = agree::pick(versions, wanted).map_or(Found::Nothing, Found::Words);
    Ok((found, left_out))
}

/// # Errors
/// When a source can't be reached or asks to wait, and nothing was found.
pub fn find(song: &Asked, list: &[u8], web: &mut Web<'_>) -> Result<(Found, bool), Trouble> {
    let wanted = Wanted::new(&song.title, &song.artist, song.millis());
    if !LENGTHS.contains(&song.seconds()) || song.title.is_empty() || song.artist.is_empty() {
        return Ok((Found::Nothing, false));
    }
    if wanted.title.wordless() {
        return Ok((Found::Wordless, false));
    }
    let trouble = match amll(song, &wanted, list, web) {
        Ok(Some(file)) => return Ok(compared(song, &wanted, file, web)),
        Ok(None) => None,
        Err(trouble) => Some(trouble),
    };
    match (lrclib(song, &wanted, web)?, trouble) {
        ((Found::Nothing, _), Some(trouble)) => Err(trouble),
        ((found, left_out), trouble) => Ok((found, left_out || trouble.is_some())),
    }
}
