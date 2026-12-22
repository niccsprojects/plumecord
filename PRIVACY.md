# Privacy

Plumecord has no analytics, no accounts and no server of its own. This page lists every outside service it can contact. Each of them sees your IP address when that happens, and requests by Plumecord itself carry the name `Plumecord`.

## On from the start

| Service | Why | What it gets | Turn it off |
|---|---|---|---|
| github.com | Looks for a signed Plumecord update at each start | A plain download request | General, Auto-update Plumecord on launch |
| updates.discord.com | Asks for the current Discord version, at most once an hour | Your Discord channel (Stable, PTB or Canary), `win` and `x64` | Updates, Hold Discord updates |

Discord keeps sending what it always sends. Its client checks for mods, and its sign-in data and crash reports have fields for the result. Crash reports go to Discord's account at sentry.io. Plumecord does not block or change any of this. Block Discord analytics only stops analytics events and client metrics.

## Only after you turn a feature on

| Feature | Service | What it gets |
|---|---|---|
| Translate | Google by default, translate-pa.googleapis.com | The text of each message you translate. In channels you list for it, every new message, also from other people |
| Translate with Kagi | translate.kagi.com | The same text and your Kagi session token. When Kagi's quota is used up, the text goes to Google |
| Translate with DeepL | api.deepl.com or api-free.deepl.com | The same text and your DeepL key |
| DeArrow | sponsor.ajay.app and dearrow-thumb.ajay.app | The ID of each YouTube video shown in your chats, or only of those you pick if you turn DeArrow by default off |
| ReviewDB | manti.vendicated.dev | See below |
| Badges from other mods | badges.equicord.org | A request for the full badge list every six hours while you use it, never for a single person |
| Badge pictures | equicord.org, badges.vencord.dev, gb.obamabot.me, nekocord.dev, codeberg.org, paicord.llsc12.me | A request for the picture when you open a profile with such a badge |
| Emoji set | mwittrien.github.io | The name of each emoji the first time it is drawn |
| Search engine | The search engine you pick, or the address you enter | The text you search for, opened in your browser, when you press the row |
| Reverse image search | Google Lens, Yandex, Bing, TinEye, SauceNAO or IQDB | The image's link, opened in your browser |
| Fix social embeds | Mirror sites such as fixupx.com, kkinstagram.com and tnktok.com | Nothing from Plumecord. The links you send point to the mirror, so Discord and everyone who opens them contacts it |
| Better YouTube embeds, Quieter Spotify embeds | None besides YouTube and Spotify | A script by Plumecord runs inside their player |

### ReviewDB

- Opening reviews sends the ID of that person or server
- Logging in is your own click. Discord then confirms your account to ReviewDB with the `identify` permission, which covers your name, ID and picture
- At login Plumecord gives its name as `fairecord`, because ReviewDB has not accepted the name Plumecord yet. So ReviewDB counts you as a user of that mod
- Once logged in, your ReviewDB token goes along with each request. ReviewDB sees whose reviews you open and gets the reviews, votes, reports and blocks you make
- Pictures of ReviewDB badges can come from badges.vencord.dev

## Extra requests to Discord

Some features ask Discord for things with your account that you would otherwise open yourself. New login alerts reads your list of signed-in devices every 20 minutes. Message link embeds loads linked messages. Message tooltips loads the message a link or reply on screen is about, and Load missing replies the original of a reply. Each is loaded once, and only from channels you can read. Fix unknown mentions loads people. Copy status links asks for the link behind a status button. Message click actions deletes your message when you click it while holding Backspace, and pins or reacts to a message if you pick that. Full size stream preview loads the preview. Show embed sends the link you press it for to Discord, which then loads the page behind it.

## Only when you do it

- Adding a theme by link contacts the site in the link
- Installing a plugin by link contacts GitHub or the site in the link. Such a plugin can reach other services if you allow it in the dialog
- Downloading a voice message opens Discord's file server in your browser
- Pressing the eye beside a zip downloads that file from Discord's file server to list what is inside. Nothing is saved
- Pressing the copy button beside a text file downloads that file from Discord's file server and copies its text. Nothing is saved
- Download all attachments downloads the files of that message from Discord's file server, after you chose where to save them. Export message saves one message as text. Neither writes anything before you picked a place. Windows treats the saved files as downloads, except on drives that can't store that, such as FAT sticks

## What stays on your PC

- Message Logger keeps deleted and edited messages for 30 days by default, in files that are not encrypted. They are other people's words, so think before you share them
- Hide messages and Hide media keep the IDs of what you hid, and Hide media a copy of the file links and embeds, so it can show them again. Discord and other people never learn what you hide
- Translate keys and the ReviewDB token are kept in files that are not encrypted either
- `launcher.log` and `runtime.log` can contain user IDs and your Windows user name

All of it is in `%LOCALAPPDATA%\Plumecord` and in the `plumecord` folder inside Discord's data folder. Uninstalling deletes both if you choose No when asked about keeping your settings.

The debug shell under General is off. When you turn it on, it listens only on your own PC, and any program there that reads its token can run code in your Discord.
