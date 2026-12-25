const AUTOMATION: &str = "Not in Plumecord, it acts on Discord for you without a click";
const ELECTRON: &str = "Only works in the old Electron app";

const REASONS: &[(&str, &str)] = &[
    (
        "FakeNitro",
        "Not in Plumecord, it gets around paid Nitro features, so it won't come. Emojis and stickers from other servers need Nitro here",
    ),
    (
        "ChannelTabs",
        "Not in Plumecord, it seems Discord is working on tabs of its own, when they come and for whom we can't say",
    ),
    (
        "SpotifyCrack",
        "Not in Plumecord, it gets around Spotify's paywall. Spotify tweaks keeps music playing in voice",
    ),
    (
        "Experiments",
        "Not in Plumecord, it unlocks Discord's internal staff tools",
    ),
    (
        "FontLoader",
        "Not in Plumecord, it downloads fonts from Google Fonts. Pick an installed font or add a font file under Look & Feel, Custom fonts",
    ),
    (
        "OpenInMpv",
        "Not in Plumecord, it starts a program on your computer, which Plumecord modules never do",
    ),
    (
        "BetterAudioPlayer",
        "Not in Plumecord, its visualizer redraws on every frame while audio plays",
    ),
    ("ScheduledMessages", AUTOMATION),
    ("WaitForSlot", AUTOMATION),
    ("TriviaAI", AUTOMATION),
    ("FollowVoiceUser", AUTOMATION),
    ("questify", AUTOMATION),
    ("emoji-spam", AUTOMATION),
    ("always-super", AUTOMATION),
    ("ConsoleJanitor", ELECTRON),
    ("CrashHandler", ELECTRON),
    ("ConcatenatedModules", "A tool for the old Electron app"),
    ("Summaries", "Discord removed this feature"),
    (
        "canary",
        "Not in Plumecord, it changes which Discord version you get",
    ),
];

const ELSEWHERE: &[(&str, &str)] = &[(
    "KeywordNotify",
    "KeywordNotify: Equicord keeps your keywords in its browser database, which Plumecord doesn't read, so please add them again",
)];

const INTERNAL: &[&str] = &[
    "Settings",
    "SupportHelper",
    "ConcatenatedComponentExtractor",
];

fn folded(name: &str) -> impl Iterator<Item = u8> + '_ {
    name.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| byte.to_ascii_lowercase())
}

#[must_use]
pub fn reason(name: &str) -> Option<&'static str> {
    REASONS
        .iter()
        .find(|(known, _)| folded(known).eq(folded(name)))
        .map(|(_, reason)| *reason)
}

#[must_use]
pub fn elsewhere(name: &str) -> Option<&'static str> {
    ELSEWHERE
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, note)| *note)
}

#[must_use]
pub fn is_internal(name: &str) -> bool {
    name.ends_with("API") || INTERNAL.contains(&name)
}
