const CLOSE: u32 = 2_000;
const LONGEST: usize = 300;

const PLAIN: &[(&str, &str)] = &[
    ("àáâãäåāăą", "a"),
    ("æ", "ae"),
    ("çćĉċč", "c"),
    ("ďđð", "d"),
    ("èéêëēĕėęě", "e"),
    ("ĝğġģ", "g"),
    ("ĥħ", "h"),
    ("ìíîïĩīĭįı", "i"),
    ("ĵ", "j"),
    ("ķ", "k"),
    ("ĺļľŀł", "l"),
    ("ñńņňŋ", "n"),
    ("òóôõöøōŏő", "o"),
    ("œ", "oe"),
    ("ŕŗř", "r"),
    ("śŝşšș", "s"),
    ("ß", "ss"),
    ("ţťŧț", "t"),
    ("þ", "th"),
    ("ùúûüũūŭůűų", "u"),
    ("ŵ", "w"),
    ("ýÿŷ", "y"),
    ("źżž", "z"),
    ("$", "s"),
    ("’'`´‘", ""),
    ("ё", "е"),
    ("&", " and "),
];

const GUESTS: &[&str] = &["feat", "ft", "featuring"];
const CREDITS: &[&str] = &["with", "from", "prod", "produced"];

const VERSIONS: &[&str] = &[
    "live",
    "remix",
    "mix",
    "acoustic",
    "unplugged",
    "instrumental",
    "karaoke",
    "cover",
    "demo",
    "edit",
    "session",
    "sessions",
    "orchestra",
    "orchestral",
    "version",
    "ver",
    "remastered",
    "piano",
];

const PHRASES: &[&str] = &["original mix", "music video", "bonus track", "m v"];

const FILLER: &[&str] = &[
    "remaster",
    "remastered",
    "digital",
    "digitally",
    "deluxe",
    "expanded",
    "edition",
    "explicit",
    "clean",
    "version",
    "ver",
    "single",
    "album",
    "original",
    "mono",
    "stereo",
    "ost",
    "soundtrack",
    "official",
    "video",
    "audio",
    "lyric",
    "lyrics",
    "visualizer",
    "visualiser",
    "hd",
    "hq",
    "4k",
    "mv",
    "anniversary",
];

const SPLITS: &[&str] = &[
    ", ", " and ", ";", " / ", "/", " x ", " feat ", " ft ", " with ", "、",
];

const LISTED: &[&str] = &[" - ", " – ", " — ", " • "];

pub fn fold(text: &str) -> String {
    let mut out = String::new();
    for letter in text.to_lowercase().chars() {
        let letter = match letter {
            '\u{300}'..='\u{36F}' => continue,
            '\u{3099}' | '\u{309A}' => {
                let voiced = if letter == '\u{3099}' { 1 } else { 2 };
                let plain = out.pop().map(|plain| u32::from(plain) + voiced);
                out.extend(plain.and_then(char::from_u32));
                continue;
            }
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(letter) - 0xFEE0).unwrap_or(letter),
            _ => letter,
        };
        if let Some((_, plain)) = PLAIN.iter().find(|(from, _)| from.contains(letter)) {
            out.push_str(plain);
        } else if letter.is_alphanumeric() {
            out.push(letter);
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug)]
pub struct Title {
    words: Vec<String>,
    guests: Vec<String>,
    wordless: bool,
}

fn pieces(title: &str) -> (String, Vec<String>) {
    let (mut main, mut added) = (String::new(), Vec::new());
    let mut deep = 0_u32;
    let mut inside = String::new();
    for letter in title.chars().take(LONGEST) {
        match letter {
            '(' | '[' | '（' | '【' | '［' => {
                deep += 1;
                if deep > 1 {
                    inside.push(' ');
                }
            }
            ')' | ']' | '）' | '】' | '］' if deep > 0 => {
                deep -= 1;
                if deep == 0 {
                    added.push(std::mem::take(&mut inside));
                    main.push(' ');
                }
            }
            _ if deep > 0 => inside.push(letter),
            _ => main.push(letter),
        }
    }
    if !inside.is_empty() {
        added.push(inside);
    }
    let mut parts = main.split(" - ").map(str::to_owned);
    let first = parts.next().unwrap_or_default();
    added.extend(parts);
    (first, added)
}

fn told(added: &str) -> Vec<String> {
    let mut folded = format!(" {} ", fold(added));
    for phrase in PHRASES {
        folded = folded.replace(&format!(" {phrase} "), " ");
    }
    let whole = folded.split_whitespace().collect::<Vec<_>>();
    let birthday = whole.contains(&"anniversary");
    let telling = whole
        .into_iter()
        .filter(|word| !FILLER.contains(word))
        .filter(|word| !(birthday && word.starts_with(|first: char| first.is_ascii_digit())))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let year = |word: &String| word.len() == 4 && word.bytes().all(|byte| byte.is_ascii_digit());
    if telling.iter().all(year) {
        Vec::new()
    } else {
        telling
    }
}

impl Title {
    pub fn of(title: &str) -> Self {
        let (main, added) = pieces(title);
        let mut found = Self {
            words: fold(&main).split(' ').map(str::to_owned).collect(),
            guests: Vec::new(),
            wordless: false,
        };
        for added in added {
            let folded = fold(&added);
            let first = folded.split(' ').next().unwrap_or_default();
            let guest = GUESTS.contains(&first);
            let version = folded.split(' ').any(|word| VERSIONS.contains(&word));
            if (guest || CREDITS.contains(&first)) && !version {
                if let Some((_, names)) = added.trim().split_once(' ').filter(|_| guest) {
                    found.guests.extend(artists(names));
                }
                continue;
            }
            let told = told(&added);
            found.wordless |= told.iter().any(|word| word == "instrumental");
            found.words.extend(told);
        }
        found.words.retain(|word| !word.is_empty());
        found.words.sort_unstable();
        found
    }

    pub const fn wordless(&self) -> bool {
        self.wordless
    }

    fn is(&self, other: &Self) -> bool {
        !self.words.is_empty()
            && self.words == other.words
            && (self.guests.is_empty()
                || other.guests.is_empty()
                || self.guests.iter().any(|guest| other.guests.contains(guest)))
    }
}

fn artists(artist: &str) -> Vec<String> {
    let whole = artist
        .chars()
        .take(LONGEST)
        .collect::<String>()
        .to_lowercase()
        .replace(['(', ')'], " ")
        .replace(" & ", " and ")
        .replace("feat.", "feat")
        .replace("ft.", "ft");
    let mut names = vec![whole.clone()];
    for split in SPLITS {
        names = names
            .iter()
            .flat_map(|name| name.split(split))
            .map(str::to_owned)
            .collect();
    }
    names.push(whole);
    for name in &mut names {
        let folded = fold(name);
        folded
            .strip_prefix("the ")
            .unwrap_or(&folded)
            .clone_into(name);
    }
    names.retain(|name| !name.is_empty());
    names
}

pub struct Wanted {
    pub title: Title,
    artists: Vec<String>,
    length: u32,
}

impl Wanted {
    pub fn new(title: &str, artist: &str, length: u32) -> Self {
        Self {
            title: Title::of(title),
            artists: artists(artist),
            length,
        }
    }

    pub fn artist<'a>(&self, theirs: impl IntoIterator<Item = &'a str>) -> bool {
        theirs
            .into_iter()
            .flat_map(|name| {
                artists(
                    &LISTED
                        .iter()
                        .fold(name.to_owned(), |name, mark| name.replace(mark, ", ")),
                )
            })
            .any(|name| self.artists.contains(&name))
    }

    pub fn title(&self, theirs: &str) -> bool {
        self.title.is(&Title::of(theirs))
    }

    pub const fn far(&self, length: u32) -> u32 {
        self.length.abs_diff(length)
    }

    pub const fn same(&self, length: u32) -> bool {
        self.length / 1_000 == length / 1_000
            || self.length.saturating_add(500) / 1_000 == length.saturating_add(500) / 1_000
    }

    pub const fn close(&self, length: u32) -> bool {
        self.far(length) <= CLOSE
    }

    pub fn named(&self, title: &str, artist: &str) -> bool {
        self.artist([artist]) && self.title(title)
    }
}
