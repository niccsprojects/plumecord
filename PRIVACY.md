# Privacy

Plumecord has no analytics, no accounts and no server of its own. This page lists every outside service it can contact. Each of them sees your IP address when that happens, and requests by Plumecord itself carry the name `Plumecord`.

## On from the start

| Service | Why | What it gets | Turn it off |
|---|---|---|---|
| github.com | Looks for a signed Plumecord update at each start | A plain download request | General, Auto-update Plumecord on launch |
| updates.discord.com | Asks for the current Discord version, at most once an hour | Your Discord channel (Stable, PTB or Canary), `win` and `x64` | Updates, Hold Discord updates |

Discord keeps sending what it always sends. Its client checks for mods, and its sign-in data and crash reports have fields for the result. Crash reports go to Discord's account at sentry.io. Plumecord does not block or change any of this. Block Discord analytics only stops analytics events and client metrics. The few events badges count, like hours played, still go out until you turn off Keep badge progress.

## Only after you turn a feature on

| Feature | Service | What it gets |
|---|---|---|
| Translate | Google by default, translate-pa.googleapis.com | The text of each message you translate. In channels you list for it, every new message, also from other people. With Auto translate on, every message you send, before it goes out |
| Translate with Kagi | translate.kagi.com | The same text and your Kagi session token. Without a token or when Kagi's quota is used up, the text goes to Google |
| Translate with DeepL | api.deepl.com or api-free.deepl.com | The same text and your DeepL key. Without a key or when DeepL's quota is used up, the text goes to Google |
| DeArrow | sponsor.ajay.app and dearrow-thumb.ajay.app | The ID of each YouTube video shown in your chats, or only of those you pick if you turn DeArrow by default off |
| ReviewDB | manti.vendicated.dev | See below |
| Badges from other mods | badges.equicord.org | A request for the full badge list every six hours while you use it, never for a single person |
| Badge pictures | equicord.org, badges.vencord.dev, gb.obamabot.me, nekocord.dev, codeberg.org, paicord.llsc12.me | A request for the picture when you open a profile with such a badge |
| Emoji set | mwittrien.github.io | The name of each emoji the first time it is drawn |
| Search engine | The search engine you pick, or the address you enter | The text you search for, opened in your browser, when you press the row |
| Reverse image search | Google Lens, Yandex, SauceNAO, IQDB, Bing, TinEye or ImgOps, all of them with All | The image's link, opened in your browser |
| Fix social embeds | Mirror sites such as fixupx.com, kkinstagram.com and tnktok.com | Nothing from Plumecord. The links you send point to the mirror, so Discord and everyone who opens them contacts it |
| Better YouTube embeds, Quieter Spotify embeds | None besides YouTube and Spotify | A script by Plumecord runs inside their player |

### ReviewDB

- Each profile popout you open sends the ID of that person, because the User Reviews card on it shows who wrote reviews. It is asked once per person and start, without your login
- Opening reviews sends the ID of that person or server
- Logging in is your own click. Discord then confirms your account to ReviewDB with the `identify` permission, which covers your name, ID and picture
- At login Plumecord gives its name as `fairecord`, because ReviewDB has not accepted the name Plumecord yet. So ReviewDB counts you as a user of that mod
- Once logged in, your ReviewDB token goes along with each request. ReviewDB sees whose reviews you open and gets the reviews, votes, reports and blocks you make
- Pictures of ReviewDB badges can come from badges.vencord.dev

## Extra requests to Discord

Some features send Discord requests with your account that its own app would not send at that moment. Except for `/debug`, each one is off until you turn it on.

On their own, while the feature is on

- New login alerts reads your list of signed-in devices when Discord starts and then every 60 minutes. You can set it to check more often, down to every 5 minutes. Discord's app reads it only when you open that list
- Fix unknown mentions loads the profile of someone mentioned in a new or loaded message when Discord does not know them, for at most three people per message. It asks at most once a second and waits when Discord tells it to
- Message link embeds loads messages that a new or loaded message links to. Message tooltips loads the message a link or reply on screen is about, Load missing replies the original of a reply. All three together ask at most once a second, once per message, and only in channels you can read
- Who reacted loads who gave a reaction that is on your screen, up to ten people for each. It asks once per reaction and again only when that reaction changes, at most once a second, and waits when Discord tells it to. The small avatars come from Discord's file server. Messages with more than 8 different reactions are left out
- Show hidden messages loads each message you hid again from Discord, once, when its channel is open and Plumecord has no copy of it. That is at most one a second
- Hide blocked messages and Block keywords load up to 300 more old messages when a page you scroll to had some to hide
- New server defaults changes the notification settings of a server right after you join it

When you press something

- Full size stream preview loads the preview, Copy status links asks for the link behind a status button
- Show Embed sends the link you press it for to Discord, which then loads the page behind it
- Favorite any media sends the link of a favorite file when you press Send in its list
- GIF shuffle sends a favorite GIF. It reads your favorites from Discord only if none are stored on your PC
- Quick delete, Show or hide embeds and Mark all as read do what they say
- Game activity button changes the setting from Activity Privacy, and Discord's app saves it to your account
- Message click actions deletes your message when you click it while holding Backspace, and pins or reacts to a message if you pick that
- Logging in to ReviewDB asks Discord to confirm your account
- The `/debug` command posts your recent Plumecord log, your Windows and Discord version and the list of features you use into the open channel

Who you blocked or ignored, your friends, the group chats you share with someone, the people Discord thinks you know, your favorite emoji and the member and online numbers of your servers come from what Discord already keeps on your PC or gets by itself. No request goes out for them.

## Only when you do it

- Adding a theme by link contacts the site in the link
- Installing a plugin by link contacts GitHub or the site in the link. Such a plugin can reach other services if you allow it in the dialog
- Downloading a voice message opens Discord's file server in your browser
- Pressing the arrow on a zip downloads that file from Discord's file server to list what is inside and to show its texts and pictures. A file is saved only if you press Download there and pick a place
- Opening Server Info loads the server icon and the avatars it lists from Discord's file server. Everything else in it comes from what Discord already keeps on your PC
- The log window of Message Logger loads the profile pictures and up to four pictures of each message it lists from Discord's file server, while it is open
- Pictures in mentions makes Discord load the small profile picture or role icon of whoever a message mentions, from Discord's file server. Which picture it is comes from what Discord already keeps on your PC
- Pressing the copy button under a text file downloads that file from Discord's file server and copies its text. Nothing is saved
- Download all attachments downloads the files of that message from Discord's file server, after you chose where to save them. Export message saves one message as text. Neither writes anything before you picked a place. Windows treats the saved files as downloads, except on drives that can't store that, such as FAT sticks, and then the message after saving says so

## What stays on your PC

- Message Logger keeps deleted and edited messages for 30 days by default, in files that are not encrypted. They are other people's words, so think before you share them
- A log you save to a file is not encrypted either. A log you add from a file stays on this PC, and only its pictures from Discord's file server load
- Relationship notifier keeps the IDs and names of your friends, incoming friend requests, servers and groups, one list per account, in files that are not encrypted. Turning it off deletes the lists. Nobody is told that you compare them
- Hide media keeps the IDs of what you hid and a copy of the file links and embeds, so it can show them again. Hide messages keeps its IDs only with Keep messages hidden after a restart on, otherwise it forgets them when Discord closes. Discord and other people never learn what you hide
- Translate keys and the ReviewDB token are kept in files that are not encrypted either
- `launcher.log` and `runtime.log` can contain user IDs and your Windows user name

All of it is in `%LOCALAPPDATA%\Plumecord` and in the `plumecord` folder inside Discord's data folder. Uninstalling deletes both if you choose No when asked about keeping your settings.

The debug shell under General is off. When you turn it on, it listens only on your own PC, and any program there that reads its token can run code in your Discord.
