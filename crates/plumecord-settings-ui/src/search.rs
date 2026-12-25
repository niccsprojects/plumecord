const ALSO_CALLED: [(&str, &str); 11] = [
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
    ("CollapseChannels", "hide"),
    ("SessionNotifier", "security hacked"),
    ("NewGuildSettings", "mute"),
    ("Translate", "language"),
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

#[must_use]
pub fn matches(query: &str, fields: &[&str]) -> bool {
    let folded: Vec<String> = fields.iter().map(|field| fold(field)).collect();
    let text = folded.join(" ");
    let compact = folded
        .iter()
        .map(|field| field.replace(' ', ""))
        .collect::<Vec<_>>()
        .join(" ");
    fold(query)
        .split_whitespace()
        .all(|word| text.contains(word) || compact.contains(word))
}

#[must_use]
pub fn starts_word(query: &str, text: &str) -> bool {
    let text = fold(text);
    fold(query)
        .split_whitespace()
        .all(|part| text.split_whitespace().any(|word| word.starts_with(part)))
}
