use std::sync::LazyLock;

const THEMES: &str = include_str!("code/themes.tsv");
const LANGUAGES: &str = include_str!("code/languages.tsv");
const ICONS: &str = include_str!("code/icons.tsv");
const LONGEST_NAME: usize = 40;

const CLASSES: [&str; 23] = [
    "k", "kc", "f", "fb", "t", "co", "n", "s", "rx", "se", "c", "v", "pr", "at", "tg", "tt", "tu",
    "ns", "o", "p", "eb", "diff+", "diff-",
];
const CONTROL: [&str; 38] = [
    "if", "else", "elif", "elsif", "for", "foreach", "while", "do", "loop", "until", "return",
    "break", "continue", "goto", "match", "switch", "case", "default", "when", "then", "end", "fi",
    "done", "esac", "try", "catch", "except", "finally", "throw", "raise", "yield", "await",
    "import", "export", "from", "with", "pass", "unless",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink {
    pub rgb: u32,
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
}

#[derive(Debug)]
pub struct CodeTheme {
    pub id: &'static str,
    pub name: &'static str,
    pub background: u32,
    pub text: u32,
    pub accent: u32,
    pub on_accent: u32,
    inks: [Ink; CLASSES.len()],
}

impl CodeTheme {
    #[must_use]
    pub fn ink(&self, class: &str, word: &str) -> Option<Ink> {
        let class = if class == "k" && CONTROL.contains(&word) {
            "kc"
        } else {
            class
        };
        let at = CLASSES.iter().position(|known| *known == class)?;
        Some(self.inks[at])
    }
}

#[derive(Debug)]
pub struct Icon {
    pub color: Option<u32>,
    pub svg: &'static str,
}

#[derive(Debug)]
pub struct Language {
    pub name: &'static str,
    pub icon: Option<Icon>,
    aliases: &'static str,
}

fn hex(cell: &str) -> Option<u32> {
    u32::from_str_radix(cell.get(..6)?, 16).ok()
}

fn ink(cell: &str) -> Option<Ink> {
    let style = cell.get(6..)?.parse().unwrap_or(0_u8);
    Some(Ink {
        rgb: hex(cell)?,
        italic: style & 1 != 0,
        bold: style & 2 != 0,
        underline: style & 4 != 0,
    })
}

fn theme(line: &'static str) -> Option<CodeTheme> {
    let mut cells = line.split('\t');
    let mut next = || cells.next();
    let (id, name) = (next()?, next()?);
    let [background, text, accent, on_accent] = [next()?, next()?, next()?, next()?].map(hex);
    let inks = cells.map(ink).collect::<Option<Vec<_>>>()?;
    Some(CodeTheme {
        id,
        name,
        background: background?,
        text: text?,
        accent: accent?,
        on_accent: on_accent?,
        inks: inks.try_into().ok()?,
    })
}

#[must_use]
pub fn themes() -> &'static [CodeTheme] {
    static READ: LazyLock<Vec<CodeTheme>> =
        LazyLock::new(|| THEMES.lines().filter_map(theme).collect());
    &READ
}

fn icon(name: &str) -> Option<Icon> {
    ICONS.lines().find_map(|line| {
        let mut cells = line.splitn(3, '\t');
        (cells.next()? == name).then_some(())?;
        Some(Icon {
            color: hex(cells.next()?),
            svg: cells.next()?,
        })
    })
}

fn languages() -> &'static [Language] {
    static READ: LazyLock<Vec<Language>> = LazyLock::new(|| {
        LANGUAGES
            .lines()
            .filter_map(|line| {
                let mut cells = line.split('\t');
                Some(Language {
                    name: cells.next()?,
                    icon: icon(cells.next()?),
                    aliases: cells.next()?,
                })
            })
            .collect()
    });
    &READ
}

#[must_use]
pub fn language(name: &str) -> Option<&'static Language> {
    if name.is_empty() || name.len() > LONGEST_NAME {
        return None;
    }
    let name = name.to_lowercase();
    let listed = |first: bool| {
        let name = &name;
        move |language: &&Language| {
            let mut aliases = language.aliases.split(' ');
            if first {
                aliases.next() == Some(name)
            } else {
                aliases.any(|alias| alias == name)
            }
        }
    };
    let all = languages();
    all.iter()
        .find(listed(true))
        .or_else(|| all.iter().find(listed(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_reads_and_has_its_own_id() {
        assert_eq!(themes().len(), THEMES.lines().count());
        assert_eq!(themes().len(), 60);
        let mut ids = themes().iter().map(|theme| theme.id).collect::<Vec<_>>();
        assert_eq!(ids[0], "dark-plus");
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), themes().len());
    }

    #[test]
    fn dark_plus_has_the_colors_of_vs_code() {
        let theme = &themes()[0];
        let rgb = |class, word| theme.ink(class, word).map(|ink| ink.rgb);
        assert_eq!((theme.background, theme.text), (0x1e_1e1e, 0xd4_d4d4));
        assert_eq!((theme.accent, theme.on_accent), (0x00_7bc8, 0xff_ffff));
        assert_eq!(rgb("k", "let"), Some(0x56_9cd6));
        assert_eq!(rgb("k", "return"), Some(0xc5_86c0));
        assert_eq!(rgb("s", "\"a\""), Some(0xce_9178));
        assert_eq!(rgb("c", "// a"), Some(0x6a_9955));
        assert_eq!(rgb("unheard", "a"), None);
    }

    #[test]
    fn a_language_is_found_by_name_and_alias() {
        for (name, shown) in [
            ("rs", "Rust"),
            ("Rust", "Rust"),
            ("c++", "C++"),
            ("py", "Python"),
            ("ts", "TypeScript"),
        ] {
            let found = language(name).unwrap();
            assert_eq!(found.name, shown, "{name}");
            assert!(found.icon.as_ref().unwrap().svg.starts_with("<svg"));
        }
        for odd in ["", " ", "no such language", &"a".repeat(400)] {
            assert!(language(odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn every_icon_and_language_reads() {
        let named = LANGUAGES
            .lines()
            .filter(|line| line.split('\t').nth(1).is_some_and(|icon| !icon.is_empty()))
            .count();
        let drawn = languages()
            .iter()
            .filter(|language| language.icon.is_some())
            .count();
        assert_eq!(languages().len(), LANGUAGES.lines().count());
        assert_eq!(drawn, named);
        for line in ICONS.lines() {
            assert!(!line.contains("<script") && !line.contains("href=\"http"));
        }
    }
}
