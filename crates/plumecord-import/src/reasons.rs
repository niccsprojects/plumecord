use plumecord_manifest::exclusion_key;

const AUTOMATION: &str = "it acts on Discord for you without a click";
const ELECTRON: &str = "Only works in the old Electron app";

const REASONS: &[(&str, &str)] = &[
    (
        "FakeNitro",
        "it gets around paid Nitro features, so it won't come. Emojis and stickers from other servers need Nitro here",
    ),
    (
        "ChannelTabs",
        "it seems Discord is working on tabs of its own, when they come and for whom we can't say",
    ),
    (
        "SpotifyCrack",
        "it gets around Spotify's paywall. Spotify tweaks keeps music playing in voice",
    ),
    ("Experiments", "it unlocks Discord's internal staff tools"),
    (
        "FontLoader",
        "it downloads fonts from Google Fonts. Pick an installed font or add a font file under Look & Feel, Custom fonts",
    ),
    (
        "OpenInMpv",
        "it starts a program on your computer, which Plumecord modules never do",
    ),
    (
        "BetterAudioPlayer",
        "its visualizer redraws on every frame while audio plays",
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
        "MessageTranslate",
        "Translate does this here, with Auto translate in its settings",
    ),
    ("canary", "it changes which Discord version you get"),
];

const ELSEWHERE: &[(&str, &str)] = &[
    (
        "BetterSessions",
        "BetterSessions: names you gave your devices stay in the old app, so please name them again",
    ),
    (
        "CustomSounds",
        "CustomSounds: your sound files stay in the old app, so please pick them again",
    ),
    (
        "KeywordNotify",
        "KeywordNotify: Equicord keeps your keywords in its browser database, which Plumecord doesn't read, so please add them again",
    ),
    (
        "MessageLoggerEnhanced",
        "MessageLoggerEnhanced: messages it saved stay in the old app, Plumecord starts a log of its own",
    ),
    (
        "ReviewDB",
        "ReviewDB: to write reviews, please log in again in its settings",
    ),
];

pub const TRANSLATE_KEY: &str =
    "Not copied, please enter it again. Until then Translate uses Google";

const INTERNAL: &[&str] = &[
    "BlockPhoenix",
    "ConcatenatedComponentExtractor",
    "DisableDeepLinks",
    "EquicordHelper",
    "FixDiscordCss",
    "NewPluginsManager",
    "Settings",
    "SupportHelper",
    "VesktopPatches",
    "WebContextMenus",
    "WebKeybinds",
    "WebPWA",
    "WebScreenShare",
    "WebScreenShareFixes",
];

#[must_use]
pub fn reason(name: &str) -> Option<&'static str> {
    REASONS
        .iter()
        .find(|(known, _)| exclusion_key(known).eq(exclusion_key(name)))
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
