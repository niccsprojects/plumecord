use plumecord_manifest::{Backend, Index, Module, Status, Toggle};

const SHORT: usize = 3;
const ALSO_CALLED: [(&str, &str); 15] = [
    (
        "DesktopThemes",
        "wallpaper engine background dark mode custom css",
    ),
    (
        "MessageLogger",
        "anti delete undelete unsend unsent history",
    ),
    ("SilentTyping", "hide invisible"),
    ("FixEmbeds", "twitter"),
    ("CustomTimestamps", "clock 24 hour 12 date seconds"),
    ("RelationshipNotifier", "unfriend removed kicked"),
    ("DisableCallIdle", "afk"),
    (
        "CustomSounds",
        "notification sound ringtone mute mp3 soundpack",
    ),
    ("CustomIdle", "afk away timeout"),
    ("CollapseChannels", "hide"),
    ("SessionNotifier", "security hacked"),
    ("NewGuildSettings", "mute"),
    ("Translate", "language"),
    ("Lyrics", "karaoke songtext sing words subtitles"),
    ("MusicPanel", "now playing song player volume tidal youtube"),
];

#[must_use]
pub fn also_called(feature: &str) -> &'static str {
    ALSO_CALLED
        .iter()
        .find(|(id, _)| *id == feature)
        .map_or("", |(_, words)| words)
}

fn fold(text: &str) -> String {
    text.to_lowercase().replace(['-', '_'], " ")
}

#[derive(Debug)]
struct Folded {
    text: String,
    compact: String,
}

impl Folded {
    fn of(fields: &[&str]) -> Self {
        let folded: Vec<String> = fields.iter().map(|field| fold(field)).collect();
        Self {
            text: folded.join(" "),
            compact: folded
                .iter()
                .map(|field| field.replace(' ', ""))
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    fn holds(&self, folded: &str) -> bool {
        folded
            .split_whitespace()
            .all(|word| self.text.contains(word) || self.compact.contains(word))
    }

    fn starts(&self, folded: &str) -> bool {
        starts_folded(folded, &self.text)
    }
}

#[must_use]
pub fn matches(query: &str, fields: &[&str]) -> bool {
    Folded::of(fields).holds(&fold(query))
}

pub(crate) fn names(toggle: &Toggle) -> Vec<&str> {
    let mut names = vec![toggle.id.as_str()];
    names.extend(toggle.vencord.iter().map(String::as_str));
    names.extend(
        toggle
            .upstream
            .as_ref()
            .map(|upstream| upstream.plugin.as_str()),
    );
    if let Backend::SunbirdPlugin { name, .. } = &toggle.backend {
        names.push(name);
    }
    names
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named<'a> {
    pub module: &'a str,
    pub toggle: &'a str,
    pub title: &'a str,
}

#[derive(Debug)]
pub struct Names<'a>(Vec<(Named<'a>, [Folded; 3])>);

impl<'a> Names<'a> {
    #[must_use]
    pub fn of(index: &'a Index) -> Self {
        let entry = |module: &'a Module, toggle: &'a Toggle| {
            let title = toggle.title.as_str();
            let mut fields = vec![title];
            let own = Folded::of(&fields);
            fields.extend(names(toggle));
            let known = Folded::of(&fields);
            fields.push(also_called(toggle.id.as_str()));
            let named = Named {
                module: module.id.as_str(),
                toggle: toggle.id.as_str(),
                title,
            };
            (named, [own, known, Folded::of(&fields)])
        };
        Self(
            index
                .modules
                .iter()
                .flat_map(|module| {
                    module
                        .toggles
                        .iter()
                        .filter(|toggle| toggle.status == Status::Shipped)
                        .map(move |toggle| entry(module, toggle))
                })
                .collect(),
        )
    }

    #[must_use]
    pub fn find(&self, query: &str, most: usize) -> Vec<Named<'a>> {
        let query = fold(query);
        let short = query.trim().chars().count() < SHORT;
        let mut found: Vec<_> = self
            .0
            .iter()
            .filter_map(|(named, steps)| {
                let rank = steps.iter().position(|step| {
                    if short {
                        step.starts(&query)
                    } else {
                        step.holds(&query)
                    }
                })?;
                Some(((rank, !steps[0].starts(&query)), *named))
            })
            .collect();
        found.sort_by_key(|(order, _)| *order);
        found
            .into_iter()
            .take(most)
            .map(|(_, named)| named)
            .collect()
    }
}

#[must_use]
pub fn starts_word(query: &str, text: &str) -> bool {
    starts_folded(&fold(query), &fold(text))
}

fn starts_folded(query: &str, text: &str) -> bool {
    query
        .split_whitespace()
        .all(|part| text.split_whitespace().any(|word| word.starts_with(part)))
}
