pub const PLACES: [(&str, &str); 119] = [
    (
        "MessageLogger",
        "In the chat, for what gets deleted or edited while it's on",
    ),
    ("MessageLoggerEnhanced", "Button in the bar over the chat"),
    ("MusicPanel", "Above your name, as soon as something plays"),
    ("Lyrics", "Show Lyrics in the menu of the Music panel"),
    ("SpotifyShareCommands", "Type /song in the message box"),
    ("MessagePeek", "Under each name in your list of DMs"),
    ("Ghosted", "Next to names in your list of DMs"),
    (
        "NoAds",
        "In the list above your DMs, and in the message box",
    ),
    (
        "SilentTyping",
        "Keyboard button in the message box, and a row in its + menu",
    ),
    (
        "SilentMessageToggle",
        "Bell in the message box, a z on it means silent",
    ),
    ("SendTimestamps", "Calendar button in the message box"),
    ("PreviewMessage", "Speech bubble button in the message box"),
    ("CharacterCounter", "By the message box, while you write"),
    ("CustomCommands", "Type /tags create in the message box"),
    (
        "NoReplyMention",
        "Press Reply in a server, the bar then says @ OFF",
    ),
    (
        "Translate",
        "On messages, and as a language button in the message box",
    ),
    ("BetterUploadButton", "The plus left of the message box"),
    (
        "AnonymiseFileNames",
        "Button on each file you attach, left of Spoiler",
    ),
    (
        "CallTimer",
        "In the voice panel above your name, during a call",
    ),
    ("VoiceChannelLog", "Button beside Mute, during a call"),
    (
        "NoiseMenu",
        "Right-click the microphone button, under Input Profile",
    ),
    (
        "IgnoreCalls",
        "Right-click a person or a group chat and pick Ignore Calls",
    ),
    ("UserVoiceShow", "After the name of anyone in voice"),
    (
        "VcNarrator",
        "Press Try it in its settings to hear the voice",
    ),
    ("GameActivityToggle", "Button next to Mute"),
    ("StatusPresets", "In the menu where you pick Online or Idle"),
    (
        "BetterActivities",
        "After names in the member and DM list and on the Friends page",
    ),
    (
        "IgnoreActivities",
        "Pick them in its settings, under Games and apps",
    ),
    (
        "BiggerStreamPreview",
        "Right-click someone who is streaming",
    ),
    ("CustomSounds", "Press Choose sounds in its settings"),
    (
        "ReverseImageSearch",
        "Right-click an image and pick Search Image",
    ),
    (
        "ViewIcons",
        "Right-click a person, group or server and pick a View row",
    ),
    ("ZipPreview", "Arrow on .zip files in the chat"),
    ("VoiceDownload", "In every voice message, after the volume"),
    (
        "FavoriteAnything",
        "Star on pictures and files, kept in the GIF picker",
    ),
    ("GifShuffle", "Button in the GIF picker"),
    (
        "GifNames",
        "Name This GIF in the menu of a GIF, /gifs lists them all",
    ),
    ("WhoReacted", "Small pictures inside each reaction"),
    (
        "MoreQuickReactions",
        "In the bar when you point at a message",
    ),
    (
        "UnsuppressEmbeds",
        "Right-click a message you may delete, then Suppress Embeds",
    ),
    (
        "MessageLinkTooltip",
        "Point at a message link, or at the line over a reply",
    ),
    (
        "ShowMessageEmbeds",
        "Right-click a link and pick Show Embed",
    ),
    (
        "FixEmbeds",
        "With the next X, Instagram or TikTok link you send",
    ),
    ("QuickDelete", "Red row in the menu of your own messages"),
    ("ViewRaw", "Button when you point at a message"),
    (
        "MessageClickActions",
        "Double-click a message to reply, or yours to edit",
    ),
    ("QuickReply", "Press Ctrl and Up to pick a message"),
    (
        "QuickMention",
        "The @ in the bar when you point at a message",
    ),
    (
        "HideMessages",
        "Hide in a message's menu, Hide DM in the menu of a DM",
    ),
    (
        "HideMedia",
        "Button on other people's messages with pictures or files",
    ),
    (
        "ExportMessages",
        "Right-click a message and pick Export Message",
    ),
    (
        "DownloadAllAttachments",
        "Button when you point at a message with files",
    ),
    (
        "FindReply",
        "Button when you point at a message that has a reply",
    ),
    (
        "CopyUserMention",
        "Right-click a person and pick Copy User Mention",
    ),
    (
        "CopyUserURLs",
        "Right-click a person and pick Copy User URL",
    ),
    (
        "Quoter",
        "Right-click a message with text and pick Quote Picture",
    ),
    (
        "JumpTo",
        "Right-click a channel, a DM or a message in a server",
    ),
    (
        "JumpToTop",
        "Arrow in the bar over the chat, left of Discord's buttons",
    ),
    ("CollapseChannels", "Button over the chat, or Ctrl+Shift+B"),
    ("ReadAll", "Under Home in the server list"),
    ("ServerListIndicators", "Under Home in the server list"),
    (
        "HideServers",
        "Right-click a server or folder, an eye brings it back",
    ),
    (
        "CustomFolderIcons",
        "Right-click a folder and pick Change Icon",
    ),
    (
        "UnreadCountBadge",
        "At the right of unread channels, once new messages come",
    ),
    (
        "TypingIndicator",
        "In the channel list, where somebody is typing",
    ),
    (
        "MemberCount",
        "Above the member list, and when you point at a server",
    ),
    ("ServerInfo", "Right-click a server and pick Server Info"),
    (
        "PermissionsViewer",
        "Right-click a server or channel and pick View Permissions",
    ),
    ("NewGuildSettings", "With the next server you join"),
    (
        "EditUsers",
        "Right-click a person and pick Edit Name and Picture",
    ),
    ("Timezones", "Right-click a person and pick Time Zone"),
    (
        "IrcColors",
        "On names in the chat, right-click a person to change one",
    ),
    ("ReviewDB", "On profiles, under User Reviews"),
    ("ShowConnections", "On profiles, and beside DMs"),
    ("MutualGroupDMs", "On other people's profiles"),
    (
        "SilenceUsers",
        "Right-click a person and pick Silence pings",
    ),
    (
        "ReplyPingControl",
        "Right-click a person to pick them, or add them in its settings",
    ),
    ("KeywordNotify", "Add your words in its settings first"),
    ("BetterSessions", "In Discord's settings, under Devices"),
    (
        "LastActive",
        "Right-click a channel or DM, Jump To My Last Message",
    ),
    ("OwnShortcuts", "Set your keys in its settings first"),
    ("TextReplace", "Add your rules in its settings first"),
    ("BlockKeywords", "Add your words in its settings first"),
    ("ContentWarning", "Add your words in its settings first"),
    ("UrlHighlighter", "Add websites in its settings first"),
    ("ClientTheme", "Pick a color in its settings first"),
    ("FontChanger", "Pick a font in its settings first"),
    ("NotificationVolume", "Set the volume in its settings first"),
    ("CustomIdle", "Set the minutes in its settings"),
    ("AutoDNDWhilePlaying", "Pick the status in its settings"),
    ("CustomTimestamps", "Set your formats in its settings"),
    (
        "OverrideForumDefaults",
        "Pick the order and layout in its settings",
    ),
    (
        "EmojiReplace",
        "In messages, pick another set in its settings",
    ),
    (
        "HideComposerButtons",
        "In the message box, pick which ones in its settings",
    ),
    (
        "ReplaceGoogleSearch",
        "Select text, right-click it and pick Search Text",
    ),
    (
        "Dearrow",
        "On YouTube videos in the chat, with a button to switch",
    ),
    (
        "ValidReply",
        "Point at the line over a reply that didn't load",
    ),
    (
        "BetterForwards",
        "On forwarded messages, and in the window to forward",
    ),
    (
        "ToastNotifications",
        "In a corner of Discord, when a new message comes",
    ),
    (
        "MessageLatency",
        "Next to the time of messages that arrived late",
    ),
    (
        "MessageColors",
        "On color codes in messages, click one to copy it",
    ),
    (
        "ShikiCodeblocks",
        "On code blocks in the chat, pick a theme in its settings",
    ),
    ("ImageFilename", "Point at an image in the chat"),
    (
        "DirectFileDownload",
        "Press the name of a file in the chat, or its Download",
    ),
    (
        "CopyFileContents",
        "Button under the preview of a text file",
    ),
    (
        "FullSearchContext",
        "Right-click a message in search results",
    ),
    (
        "CopyStatusUrls",
        "Right-click a person whose status has buttons",
    ),
    (
        "CopyProfileColors",
        "Right-click a person after you opened their profile",
    ),
    (
        "BetterRoleContext",
        "Right-click a role on a profile or a role mention",
    ),
    (
        "MoreUserTags",
        "After names in the chat, the member list and profiles",
    ),
    (
        "PlatformIndicators",
        "After names in the chat, in lists and on profiles",
    ),
    (
        "TypingTweaks",
        "Under the message box, when somebody is typing",
    ),
    ("FakeProfileThemes", "On other people's profiles"),
    ("GlobalBadges", "On profiles, with Discord's own badges"),
    (
        "ShowTimeoutDuration",
        "Before names in the chat, while a timeout lasts",
    ),
    (
        "ShowHiddenThings",
        "Point at a server that paused its invites",
    ),
    ("BetterFolders", "Open a folder in the server list"),
    ("CleanChannelName", "In the channel list"),
    ("DesktopThemes", "Pick one on the Themes page"),
];

#[must_use]
pub fn where_to_look(feature: &str) -> Option<&'static str> {
    PLACES
        .iter()
        .find(|(id, _)| *id == feature)
        .map(|(_, place)| *place)
}
