<div align="center">

<img src=".github/images/logo.svg" alt="" width="72">

# Plumecord

See deleted messages, control your music and give it your own look.

More than 150 extras for Discord's new Windows app, each with its own switch.

<a href="https://github.com/niccsprojects/plumecord/releases/latest/download/Plumecord-Setup.exe"><img src=".github/images/download.svg" alt="Download for Windows" height="56"></a>

Only for Discord's new app, Phoenix. **[Do I have it?](#download)**

<img src=".github/images/chat.webp" alt="A chat with a deleted message still there in red, the old text under an edited one, and a song with its lyrics above your name. The people in it are made up" width="800">

<table>
<tr>
<td width="400"><b>Deleted messages stay</b><br>From the moment you turn it on</td>
<td width="400"><b>Music above your name</b><br>With lyrics if you want</td>
</tr>
<tr>
<td><b>Last message in your DMs</b><br>Read it without opening the chat</td>
<td><b>Your own look</b><br>Themes, wallpapers and videos</td>
</tr>
</table>

[![Latest release](https://img.shields.io/github/v/release/niccsprojects/plumecord?include_prereleases&label=Latest%20release)](https://github.com/niccsprojects/plumecord/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/niccsprojects/plumecord/Plumecord-Setup.exe?displayAssetName=false&label=Downloads&color=2ea043)](https://github.com/niccsprojects/plumecord/releases)

**[Install](#install) · [Features](#features) · [Coming from Vencord](#coming-from-vencord) · [FAQ](#faq) · [Remove it](#remove) · [Bugs](#bugs)**

</div>

## Download

> [!IMPORTANT]
> Plumecord only works with Discord's new app, which Discord calls **Phoenix**. To check, open User Settings in Discord on this PC, search for `Phoenix` and open the result.

- **You're using Phoenix** means you're ready
- **Switch to Phoenix** means you press it, and Discord restarts in the new app
- If nothing shows up and you use Vencord or Equicord, turn off **Block Discord Phoenix** in its settings and look again
- Otherwise Discord hasn't opened it for your account yet, and you have to wait

Discord decides who gets it. For now that's people with full Nitro (not Basic or Classic) and a few others, and everybody gets it later. [Discord's page](https://support.discord.com/hc/en-us/articles/45653406599575-How-to-Try-Discord-Phoenix-with-Nitro-Early-Access) gives no date, and Plumecord can't get it for you.

<a name="install"></a>
<a href="https://github.com/niccsprojects/plumecord/releases/latest/download/Plumecord-Setup.exe"><img src=".github/images/download.svg" alt="Download for Windows" height="56"></a>

1. Click the button. If your browser holds the file back, open its list of downloads and choose to keep the file. In Edge that's the three dots, **Keep**, **Show more** and **Keep anyway**
2. Open `Plumecord-Setup.exe`. If a blue Windows window says it protected your PC, click **More info**, the small link in the text, and then **Run anyway** ([why, with a picture](#windows-warning))
3. Read the note in the setup and click **Install**. Discord opens with Plumecord, the first start can take a minute. From then on, open Discord like you always do
4. A welcome window in Discord shows you a few things to try. Turn on what you like. If you used Vencord or Equicord on this PC, you can bring your setup over instead

The green **Code** button at the top of this page only gives you the source code. GitHub builds the setup from exactly that code, and you can [check it yourself](SECURITY.md#how-releases-are-signed).

Updates install by themselves, and a small notice then shows you what's new. Right now Plumecord runs on 64-bit Windows 10 and 11. Support for everything Sunbird runs on is planned, so Linux, macOS, Android, iOS and Windows on Arm too.

<details>
<summary>Install with PowerShell</summary>

<br>

This downloads the same setup, checks its hash and signature and opens it, without admin rights.

```powershell
irm https://github.com/niccsprojects/plumecord/releases/latest/download/install.ps1 | iex
```

</details>

> [!WARNING]
> Client mods are against Discord's Terms of Service, and Discord can see that your app is modified. **It can cost you your account**, like Vencord, BetterDiscord or any other mod. If you can't risk that, don't use Plumecord.

Plumecord tries to keep that risk small, but it can't take it away.

- In the settings, features are marked **Reads data**, **Sends requests**, **Third-party service** or **Account risk** where that applies. Features marked Account risk ask before they turn on. Right now that's only Stay in calls
- It never sends messages, reacts, joins calls or accepts requests without your click. Some features do ask Discord for data on their own while they're on, and New server defaults sets the notifications of servers you join. [PRIVACY.md](PRIVACY.md) lists all of it
- It doesn't get you past Discord's check for who may use Phoenix. Sunbird, the engine under it, can do that, and Plumecord leaves that part out
- Plugins that get around a paywall, like FakeNitro, aren't included

Plumecord is an unofficial beta and has nothing to do with Discord. Things break now and then, mostly after Discord updates. If your Discord version isn't supported yet, Discord starts without Plumecord and tells you.

## Features

Most features started as plugins for [Vencord](https://github.com/Vendicated/Vencord) and [Equicord](https://github.com/Equicord/Equicord), and everything runs on [Sunbird](https://github.com/sunbird-tools/sunbird). See [Credits](#credits).

Plumecord keeps the messages others delete or edit, puts your own themes and wallpapers into Discord (also videos and Wallpaper Engine items), shows the lyrics of your song, hides that you're typing and translates messages. X, Instagram and TikTok links you send get working previews again. You find everything in Discord's settings under Plumecord Settings, and almost all of it is off until you turn it on.

<p align="center"><img src=".github/images/lyrics.jpg" alt="The lyrics of a song over the whole Discord window, next to its cover and the player" width="800"></p>

In Discord the features sit in other groups than in the lists here. Type a feature's name into the search at the top of Discord's settings and click the result. Names of Vencord plugins work too.

<p align="center"><img src=".github/images/settings.png" alt="The Features page in Discord's settings, with all groups, a search and what's new" width="800"></p>

<details>
<summary><b>Message logger</b> (2)</summary>

| Feature | What it does |
|---|---|
| **Keep deleted and edited messages** | You still see what others deleted or changed |
| **Message log window and ghost pings** | Search everything that was kept, including ghost pings |

</details>

<details>
<summary><b>Messages</b> (38)</summary>

| Feature | What it does |
|---|---|
| **Silent typing** | Others don't see when you're typing |
| **Silent messages** | Send messages without a ping or sound |
| **Text replace** | Replaces words in your messages as you send them |
| **Send timestamps** | Send times that show in each reader's own time zone |
| **No ping on your replies** | Your replies start with the ping turned off |
| **Ctrl+Enter to send** | <kbd>Enter</kbd> starts a new line, <kbd>Ctrl</kbd>+<kbd>Enter</kbd> sends |
| **Translate** | Translate messages, and your own before you send them |
| **Character counter** | See how long your message is while you write it |
| **Plain link paste** | A link pasted over selected text replaces the text |
| **Message preview** | See your message as it will look before you send it |
| **Custom commands** | Save texts as tags and send them with your own slash commands |
| **Jump to** | Right-click a channel or DM to jump to its first or last message |
| **Jump to your last message** | Right-click a channel or DM to jump to what you wrote last |
| **Jump to top** | An arrow over the chat that jumps to its first message |
| **Keep current channel** | Discord opens the channel you had open last |
| **Recent chats with Ctrl+Tab** | Hold <kbd>Ctrl</kbd> and press <kbd>Tab</kbd> to pick one of your last chats |
| **Your own shortcuts** | Set keys for lyrics, music, themes and more |
| **Quick delete** | Delete your messages without the confirmation |
| **View raw** | See and copy the raw text and data of messages and more |
| **Message click actions** | Reply, edit or delete by clicking a message |
| **Quick reply** | Reply and edit with <kbd>Ctrl</kbd> and the arrow keys |
| **Quick mention** | A button over messages that mentions the author |
| **Show all message buttons** | Every message button without holding <kbd>Shift</kbd> |
| **Pin without asking** | Pin and unpin messages without Discord's question |
| **Full menu in search results** | Reply, edit and more when you right-click a result |
| **Quote picture** | Turn a message into a picture with name and avatar |
| **Hide messages** | Hide single messages and DMs, only on this PC |
| **Hide media** | Hide a message's pictures, files and embeds on this PC |
| **Export messages** | Save a message as a text file |
| **Download all attachments** | Save every image and video of a message at once |
| **Copy file contents** | Copy the text of an attached file |
| **Preview any link** | Get the preview when a link shows none |
| **Find reply** | Jump from a message to its first reply |
| **Better forwards** | See where a forward is from and choose what you forward |
| **Copy mention** | Copy a mention of someone from their right-click menu |
| **Copy user URLs** | Copy a link to someone's profile from their right-click menu |
| **Copy status links** | Copy the links behind the buttons in someone's status |
| **Copy profile colors** | Copy the two color codes of someone's profile |

</details>

<details>
<summary><b>Look and reading</b> (14)</summary>

| Feature | What it does |
|---|---|
| **Themes** | Turns on the theme you pick, make or import on the Themes page. The wallpaper can take the colors of the song that plays, and each account can keep its own theme |
| **Custom fonts** | Pick your own fonts for Discord |
| **Client theme** | Tint Discord's grays with one color |
| **Emoji set** | Emoji in Apple's, Google's or another style |
| **Message delay** | Show when a message arrived late |
| **Tables** | Tables people type with `\|` and dashes show as real tables |
| **Color codes** | Codes like `#FF0042` show in their color, and a click copies them |
| **Tone indicators** | Point at a tag like `/srs` or `/j` to read what it means |
| **Open all spoilers** | <kbd>Ctrl</kbd>-click one spoiler to open all of them in its message |
| **Cover words you choose** | Your words look like a spoiler until you click them |
| **No gap under code blocks** | Text under a code block starts right below it |
| **Custom timestamps** | Show message times in your own format |
| **Don't round times** | After 7.6 years it says 7 years ago, not 8 |
| **Better code blocks** | Adds themes, line numbers and a copy button to code |

</details>

<details>
<summary><b>Links and embeds</b> (14)</summary>

| Feature | What it does |
|---|---|
| **Show or hide embeds** | Take previews off a message for everyone, or bring them back |
| **Fix social embeds** | Working previews for X, Instagram and TikTok links you send |
| **DeArrow** | YouTube titles and thumbnails without clickbait, by the community |
| **Message link embeds** | Shows the message behind a message link |
| **Message tooltips** | Point at a message link or a reply to read the message |
| **Plain message links** | Message links from PTB or Canary are sent as normal discord.com links |
| **Load missing replies** | Shows the message a reply answers when Discord couldn't load it |
| **Reply timestamps** | Replies show when the message they answer was sent |
| **Link colors** | Links to websites you pick get their own color |
| **Open links in apps** | Spotify, Steam and other links you click open in their apps |
| **Always trust links** | Links open without Discord asking, also ones that hide where they lead |
| **Better YouTube embeds** | YouTube players without ads, and more videos play inside Discord |
| **Quieter Spotify embeds** | Spotify players in messages start at the volume you pick |
| **Search engine** | Search selected text with an engine you pick |

</details>

<details>
<summary><b>Media, emoji and GIFs</b> (21)</summary>

| Feature | What it does |
|---|---|
| **Reverse image search** | Find an image on Google, Yandex, SauceNAO, TinEye and more |
| **View icons** | Open and save avatars, icons and banners full size |
| **Full quality images** | Images open in full quality, not as Discord's smaller copies |
| **No image grid** | Images in a message sit one under another, uncropped |
| **Image file names** | Point at an image to see its file name |
| **Keep image links** | The link stays visible above its image |
| **GIF descriptions** | GIFs without alt text get one from their tags or file name |
| **Zip preview** | See what is inside a zip before you save it |
| **Direct file download** | Files save to a folder you pick, not through your browser |
| **Download voice messages** | A download button in every voice message, after the volume |
| **More avatar zoom** | Zoom in further when you crop an avatar or server icon |
| **More quick reactions** | More emoji in the bar when you point at a message |
| **Favorite any media** | Add images, videos and files to your favorites |
| **GIF shuffle** | A button in the GIF picker that sends a random favorite |
| **GIF names** | Name your GIFs and send them with `:name:` |
| **Paste GIFs** | Picked GIFs wait in the message box until you send |
| **Favorite emoji first** | Your favorites come first when you type an emoji name |
| **Paste stickers** | Picked stickers wait in the message box until you send |
| **Favorite GIFs first** | The GIF picker opens on your favorites |
| **Who reacted** | Shows who reacted, right inside each reaction |
| **Upload with one click** | Click the plus to upload a file, right-click it for its menu |

</details>

<details>
<summary><b>Notifications</b> (11)</summary>

| Feature | What it does |
|---|---|
| **New login alerts** | A banner when your account signs in on a new device |
| **Notification volume** | Set how loud Discord's own sounds are |
| **Notification title** | Windows notifications say who replied to whom, and where |
| **One ping per DM** | Only the first unread message of a chat makes a sound |
| **Reply ping control** | Only people you pick ping you when they reply to you |
| **Silence people** | People you pick no longer ping you |
| **Open account badge** | The taskbar badge counts only the account you have open |
| **Better sessions** | Name your devices and see which ones are new |
| **Removal alerts** | A banner when you lose a friend, server, group or role |
| **Keyword pings** | Messages with your keywords ping you like a mention |
| **Messages as cards** | New messages come up as small cards inside Discord |

</details>

<details>
<summary><b>Voice and streaming</b> (22)</summary>

| Feature | What it does |
|---|---|
| **Call timer** | How long you've been in the call |
| **Stay in calls** | Discord no longer removes you from calls when you're idle |
| **Ignore calls** | Calls from people or groups you pick don't ring |
| **Double-click to join** | Join voice channels only with a double-click |
| **Voice indicator** | An icon after the name of anyone in voice |
| **Full size stream preview** | See what someone is streaming before you join |
| **Music panel** | What's playing, with buttons, above your name |
| **Share the song** | `/song` writes what's playing into your message box |
| **Lyrics** | Words that follow the song, from the Music panel |
| **Spotify tweaks** | Spotify keeps playing while you talk in voice |
| **Noise suppression in the menu** | Pick Krisp, Standard or None from the microphone menu |
| **Call log** | Who joined, left or moved while you were in the call |
| **Voice badge on muted servers** | Muted servers also show when someone is in voice |
| **Say who joins** | A voice tells you who joins, leaves or moves out of your call |
| **Your own sounds** | Play your own files instead of Discord's sounds, or turn some off |
| **Secret ringtone** | Calls always ring with one of Discord's two secret ringtones |
| **Game activity button** | A button next to Mute that shows or hides the game you play |
| **Idle time** | Choose when Discord sets you idle, or never |
| **Activity icons** | Shows after the name what people play or listen to |
| **Hide games and apps** | Pick games and apps that never show on your profile |
| **Status presets** | Save custom statuses and set one again with a click |
| **Status while you play** | Sets you to Do Not Disturb in a game, and back after it |

</details>

<details>
<summary><b>People and servers</b> (44)</summary>

| Feature | What it does |
|---|---|
| **Show usernames** | Usernames before nicknames in chat |
| **Private names and pictures** | Give people a name and a picture that only you see |
| **Role colors everywhere** | Role colors in mentions, reactions, polls and voice |
| **Name colors** | A steady color for names without a role color |
| **Time zones** | See what time it is for the people you pick |
| **Badges from other mods** | Shows badges people have in Vencord and other mods |
| **Fix unknown mentions** | Names instead of `@unknown-user` |
| **Expand roles** | Profiles show every role right away |
| **Typing in channel list** | See in the channel list where people are typing |
| **Pictures in mentions** | Profile pictures before names, role icons after them |
| **More tags on names** | Tags for server owners, admins, mods and webhooks |
| **Roles in chat** | The highest role of someone next to their name in messages |
| **Badges in chat** | Discord's profile badges next to names in messages |
| **Owner crown** | The crown beside a server's owner in the member list |
| **More in role menus** | See who has a role, copy its color, view its icon |
| **Always animate** | Profile pictures and server icons move without pointing |
| **Round status dots** | Every status dot is a full circle, told apart by its color |
| **Typing tweaks** | Profile pictures and role colors where it says who is typing |
| **Platform icons** | Shows if people are on desktop, phone, web or console |
| **ReviewDB** | Read and write reviews of people and servers |
| **Linked accounts on profiles** | Icons of someone's linked accounts on their profile |
| **Community banners** | Banners from the USRBG list for people without their own |
| **Profile colors from bios** | Shows the two profile colors some people hide in their bio |
| **Mutual groups** | See which group chats you share with someone |
| **Member count** | Total and online members above the member list |
| **New server defaults** | Your notification settings for every server you join |
| **Timeout duration** | See how long someone's timeout still lasts |
| **Server info** | A server's owner, age, boosts and more in one place |
| **Permissions viewer** | See who may do what, and which role gives it |
| **Show paused invites** | See when a server has paused its invites |
| **Show hidden channels** | See channels you have no access to in the channel list |
| **Forum defaults** | Forums open sorted and laid out the way you like |
| **Friend and server counts** | Friends online or your server count under Home |
| **Mark all as read** | A button that marks every server as read |
| **Collapse channel list** | Fold the channel list away with a button or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>B</kbd> |
| **Resize the member list** | Drag its left edge, as you do with the channel list |
| **Better folders** | Open folders get a bar of their own and can close by themselves |
| **Plain folder icons** | Closed folders show a folder, not four small server icons |
| **Own folder icons** | Give a folder a picture or an emoji of your own |
| **Hide servers** | Right-click a server or folder to hide it from the list |
| **Unread counts** | See how many messages you haven't read in a channel |
| **Plain channel names** | Channel names without emoji and decoration |
| **Last message in DMs** | See the last message under each name, and how old it is |
| **Unanswered DMs** | A small ghost on DMs where you didn't write back |

</details>

<details>
<summary><b>Privacy and filters</b> (9)</summary>

| Feature | What it does |
|---|---|
| **Block Discord analytics** | Stops Discord's reports on how you use the app |
| **Clean links** | Remove tracking from links you send and receive |
| **Anonymous file names** | Others see a new name instead of your file's name |
| **Keep apps out of Discord** | Games and apps on your PC can't connect to Discord |
| **Streamer mode while you stream** | Turns on Discord's streamer mode when you share your screen |
| **Block keywords** | Hide messages that contain words you choose |
| **Hide blocked messages** | Messages from blocked people disappear completely |
| **Blur NSFW** | Blur media in age-restricted channels until you point at it |
| **Show likely spammers** | Show messages from people Discord marks as likely spammers |

</details>

<details>
<summary><b>Less clutter</b> (8)</summary>

| Feature | What it does |
|---|---|
| **Hide Nitro and Shop** | Removes Nitro, Shop, Quests and the Gift button |
| **Hide message box buttons** | Hide the Gift, GIF, sticker and Apps buttons, each on its own |
| **Hide request badges** | Removes the counts for requests and Nitro offers |
| **Plain profiles** | No Nitro colors on other people's profiles |
| **Fewer animations** | Messages appear and disappear without fading |
| **No F1 help** | <kbd>F1</kbd> no longer opens Discord's help page |
| **No onboarding delay** | Server welcome screens open without the 3 second wait |
| **Better settings** | Settings open without fading, and the gear menu by your name is sorted |

</details>

## Coming from Vencord

Plumecord is inspired by Vencord and Equicord.

> [!TIP]
> Plumecord can take over your settings from Vencord, Equicord, Vesktop and Equibop. It shows you a list first, says when everything is there, and **Go Back** under General undoes it. Your old files stay as they are.

Vencord themes and QuickCSS don't work in the new app.

## FAQ

<a name="windows-warning"></a>
<details>
<summary><b>Why does Windows warn me?</b></summary>

<br>

<img src=".github/images/smartscreen.svg" alt="Drawing of the blue Windows window, with Run anyway marked" width="420">

Windows does this for every program it hasn't seen often. A certificate with the maker's name costs money every year and Plumecord has none, so each new version starts from zero. The warning doesn't say the file is bad, and it doesn't say it's good either.

To be sure you have the real file, only download it from here. You can also compare its SHA-256 with the one on the [release page](https://github.com/niccsprojects/plumecord/releases/latest) by running `Get-FileHash .\Plumecord-Setup.exe` in PowerShell in your Downloads folder.

If there is no **Run anyway**, Smart App Control or the owner of the PC blocks unknown programs. Please don't turn that off just for Plumecord.

</details>

<details>
<summary><b>My antivirus blocks it</b></summary>

<br>

Plumecord loads its code into Discord, and some antivirus programs don't like that, whatever the code does. Compare the SHA-256 of the setup with the one on the [release page](https://github.com/niccsprojects/plumecord/releases/latest). If it's the same, you have the real file and can allow it. If you're not sure, leave it.

</details>

<details>
<summary><b>Can I get banned, and can Discord see it?</b></summary>

<br>

It can cost you your account, like any other mod. If you can't risk that, don't use Plumecord.

Discord can see it. Its app checks for mods and knows the engine under Plumecord by name, so expect Discord to see it, also in its crash reports. Plumecord doesn't hide itself, doesn't touch those reports and doesn't get anyone past Discord's check for the new app.

</details>

<details>
<summary><b>Does it get my password or my login?</b></summary>

<br>

Plumecord never asks for your password. It runs inside Discord, so features that load something from Discord use the login that's open there, and they send it only to Discord. The code is public, and a way for a plugin or theme to get at your login counts as a [security problem](SECURITY.md).

</details>

<details>
<summary><b>What changes on my PC?</b></summary>

<br>

These are on from the start, and each one can be turned off in Plumecord Settings.

| What | Where to turn it off |
|---|---|
| Discord opens with Plumecord when you sign in to Windows | General, Start when you sign in |
| A small helper keeps running and restarts Discord with Plumecord if it opens without it | General, Always start Discord with Plumecord |
| Discord's own updates wait until Plumecord supports the new version | Updates, Wait with Discord updates |
| Plumecord looks for its own signed updates | Updates, Update Plumecord automatically |
| Plumecord has an icon in the system tray | General, Tray icon |
| The taskbar badge counts only the account you have open | Notifications & Pings, Open account badge |

You open Discord with the same icon as before. The helper sees that and restarts Discord with Plumecord right away. With its switch off it asks you each time instead, and **No** opens Discord without Plumecord.

While Discord's updates wait, you also don't get the fixes in them. If you don't want that, turn the switch off. Discord then starts without Plumecord until Plumecord supports the new version.

Plumecord goes into `%LOCALAPPDATA%\Plumecord`. It makes no icons of its own and leaves Discord's alone. Its settings are in a `plumecord` folder inside Discord's data folder. Discord's program files stay untouched.

</details>

<a name="remove"></a>
<details>
<summary><b>How do I remove it?</b></summary>

<br>

1. Press **Installed Apps** in Plumecord Settings, General, or open Windows Settings, then Installed apps. Uninstall Plumecord there
2. **Keep My Settings** leaves your settings, plugins, themes, the messages Message Logger saved and your saved logins for a later install. **Delete Everything** deletes them. Discord closes for this if it's open
3. Unpin Plumecord from the taskbar if you pinned it in an older version

Discord, your login and Discord's own data stay. The uninstaller can't delete itself, so a copy named `plumecord-uninstall-*.exe` stays in `%TEMP%`, and you can delete it.

If Plumecord isn't in the list, press <kbd>Win</kbd>+<kbd>R</kbd> and enter `%LOCALAPPDATA%\Plumecord\plumecord.exe --uninstall`.

</details>

<details>
<summary><b>What does it send, and to whom?</b></summary>

<br>

Plumecord has no analytics and no server of its own. By default it asks GitHub for its updates and Discord's update server for the current Discord version. Some features use other services once you turn them on, and [PRIVACY.md](PRIVACY.md) lists all of them.

It runs inside Discord and can reach everything Discord can, your account too. That's why you should only get it from here. It never sends messages, reacts, joins calls or accepts anything on its own.

</details>

## Bugs

> [!NOTE]
> **Copy Report** in Plumecord Settings, **General**, below **Something is wrong**, copies your versions and which features are on. No names, IDs or messages, and nothing is sent.

Paste it into a [bug report](https://github.com/niccsprojects/plumecord/issues/new?template=bug.yml). Please check first whether it also happens without Plumecord, and if it doesn't, don't report it to Discord. Security problems go to [SECURITY.md](SECURITY.md).

Not sure if it's a bug, or just a question? Ask in [Discussions](https://github.com/niccsprojects/plumecord/discussions/new?category=q-a).

## Building

[CONTRIBUTING.md](CONTRIBUTING.md) explains the setup. `cargo build` builds the tools and shared crates. On Windows, `cargo xtask dist --channel alpha --version 0.1.0-dev.1 --serial 1` builds the mod itself, from a commit without open changes.

## Credits

Most features started as plugins for [Vencord](https://github.com/Vendicated/Vencord) and [Equicord](https://github.com/Equicord/Equicord), and some come from BetterDiscord. Plumecord runs on [Sunbird](https://github.com/sunbird-tools/sunbird), the engine that gets code into the new app and keeps it working across Discord versions. A big thanks to everyone behind them. [CREDITS.md](CREDITS.md) names each plugin and its authors.

Lyrics belong to their writers and publishers. Plumecord doesn't own them, gives nobody rights to them, and names the source they come from under the words.

Plumecord's own code is under GPL-3.0-or-later, see [LICENSE](LICENSE). Sunbird, its plugins and Plumecord's patches to them are under EUPL-1.2. About half of those plugins also hold GPL-3.0 code or texts, and [CREDITS.md](CREDITS.md) names them.
