# Privacy

Plumecord has no analytics, no accounts and no server of its own. This page lists every outside service it can contact and everything it keeps on your PC. The short version comes first, the details below it.

## Short version

- From the start it only contacts GitHub, for its own updates, and Discord's update server, for the current Discord version
- Every other service is contacted only after you turn on a feature that needs it, or when you add a theme or plugin by link
- Some features send Discord extra requests with your account. Each of them is off until you turn it on
- Discord keeps sending what it always sends, also that your app is modified. Plumecord doesn't block or change that part
- Several features keep data on your PC in files that are not encrypted. Below it says what each one keeps and how to delete it
- Copy Report and `/debug` send nothing. They only copy text for you to paste

Every service sees your IP address when it is contacted, and requests by Plumecord itself carry the name `Plumecord`.

## On from the start

| Service | Why | What it gets | Turn it off |
|---|---|---|---|
| github.com | Looks for a signed Plumecord update at each start, then ten minutes after you sign in to Windows and every four hours | A plain download request | General, Update Plumecord automatically |
| updates.discord.com | Asks for the current Discord version, at most once an hour | Your Discord channel (Stable, PTB or Canary), `win` and `x64` | Updates, Wait with Discord updates |

Discord keeps sending what it always sends. Its client checks for mods, and its sign-in data and crash reports have fields for the result. Crash reports go to Discord's account at sentry.io. Plumecord does not block or change any of this. Block Discord analytics only stops analytics events and performance reports. The few events badges count, about games you play and your streams, still go out until you turn off Keep badge progress.

## Features that use other services

Each of these is contacted only after you turn the feature on.

| Feature | Service | What it gets |
|---|---|---|
| Translate | Google by default, translate-pa.googleapis.com | The text of each message you translate. In channels you list for it, every new message, also from other people. With Auto translate on, every message you send, before it goes out |
| Translate with Kagi | translate.kagi.com | The same text and your Kagi session token. Without a token or when Kagi's quota is used up, the text goes to Google |
| Translate with DeepL | api.deepl.com or api-free.deepl.com | The same text and your DeepL key. Without a key or when DeepL's quota is used up, the text goes to Google |
| DeArrow | sponsor.ajay.app and dearrow-thumb.ajay.app | The ID of each YouTube video in a message Discord loads or gets, also in channels you don't have open, or only of those you pick if you turn DeArrow by default off |
| ReviewDB | manti.vendicated.dev | See below |
| Badges from other mods | badges.equicord.org | A request for the full badge list when Discord starts, if the last one is older than six hours, never for a single person |
| Badge pictures | equicord.org, badges.vencord.dev, gb.obamabot.me, nekocord.dev, codeberg.org, paicord.llsc12.me | A request for the picture when you open a profile with such a badge |
| Emoji set | mwittrien.github.io | The name of each emoji the first time it is drawn |
| Search engine | The search engine you pick, or the address you enter | The text you search for, opened in your browser, when you press the row |
| Reverse image search | Google Lens, Yandex, SauceNAO, IQDB, Bing, TinEye or ImgOps, all of them with All | The image's link, opened in your browser |
| Linked accounts on profiles | The site of the account, like steamcommunity.com | The address of its page, opened in your browser when you press the icon |
| Fix social embeds | Mirror sites such as fixupx.com, kkinstagram.com and tnktok.com | Nothing from Plumecord. The links you send point to the mirror, so Discord and everyone who opens them contacts it |
| Better YouTube embeds, Quieter Spotify embeds | None besides YouTube and Spotify | A script by Plumecord runs inside their player |

### ReviewDB

- Each profile you open sends the ID of that person, because the User Reviews card on it shows who wrote reviews. It is asked once per person and start, without your login
- Opening reviews sends the ID of that person or server
- Logging in is your own click. Discord then confirms your account to ReviewDB with the `identify` permission, which covers your name, ID and picture
- At login Plumecord gives its name as `fairecord`, because ReviewDB has no entry for Plumecord yet. ReviewDB's developer agreed to that for now, and ReviewDB counts you as a user of that mod until then
- Once logged in, your ReviewDB token goes along with each request. ReviewDB sees whose reviews you open and gets the reviews, votes, reports and blocks you make
- Pictures of ReviewDB badges can come from badges.vencord.dev

## Extra requests to Discord

Some features send Discord requests with your account that its own app would not send at that moment. Each one is off until you turn it on.

### On their own, while the feature is on

- New login alerts reads your list of signed-in devices when Discord starts and then every 20 minutes. You can set it to anything from 5 to 60 minutes. Discord's app reads it only when you open that list
- Fix unknown mentions loads the profile of someone mentioned in a new or loaded message when Discord does not know them, for at most three people per message. It asks at most once a second and waits when Discord tells it to
- Message link embeds loads messages that a new or loaded message links to. Message tooltips loads the message a link or reply on screen is about, Load missing replies the original of a reply. All three together ask at most once a second, once per message, and only in channels you can read
- Who reacted loads who gave a reaction that is on your screen, up to ten people for each. It asks once per reaction and again only when that reaction changes, at most once a second, and waits when Discord tells it to. The small avatars come from Discord's file server. Messages with more than 8 different reactions are left out
- Show hidden messages loads each message you hid again from Discord, once, when its channel is open and Plumecord has no copy of it. That is at most one a second
- Hide blocked messages and Block keywords load up to 300 more old messages when a channel you open or scroll through had some to hide
- New server defaults changes the notification settings of a server right after you join it

### When you press something

- Full size stream preview loads the preview, Copy status links asks for the link behind a status button
- Show Embed sends the link you press it for to Discord, which then loads the page behind it
- Favorite any media gives images and videos Discord's own star, so those are saved to your account. Files stay on this PC, and Send in their list sends the link
- GIF shuffle sends a favorite GIF. It reads your favorites from Discord only if none are stored on your PC
- Favorite emoji first reads your favorite emoji from Discord once, and only if none are stored on your PC
- Jump to top and Jump to ask for the first or last message of the channel you jump in. For the messages of one person they use Discord's own search
- Quick delete, Show or hide embeds and Mark all as read do what they say
- Game activity button changes the setting from Activity Privacy, and Discord's app saves it to your account
- Message click actions deletes your message when you click it while holding Backspace, and pins or reacts to a message if you pick that. Double-clicking again takes back the main reaction and the others it added
- Logging in to ReviewDB asks Discord to confirm your account

Who you blocked or ignored, your friends, the group chats you share with someone, the people Discord thinks you know and the member and online numbers of your servers come from what Discord already keeps on your PC or gets by itself. No request goes out for them.

## Links you add

- Adding a theme by link contacts the site in the link
- Installing a plugin by link contacts GitHub or the site in the link. Such a plugin can reach other services if you allow it in the dialog

## Pictures and files from Discord

- The settings of Message click actions load the pictures of the server emoji you typed there from Discord's file server
- Downloading a voice message opens Discord's file server in your browser
- Direct file download gets the file you press from Discord's file server, after you chose where to save it
- Pressing the arrow on a zip downloads that file from Discord's file server to list what is inside and to show its texts and pictures. A file is saved only if you press Download there and pick a place
- Opening Server Info loads the server's icon and banner and the avatars it lists from Discord's file server. Everything else in it comes from what Discord already keeps on your PC
- The log window of Message Logger loads the profile pictures and up to four pictures of each message it lists from Discord's file server, while it is open
- Full quality images loads larger copies of the pictures in chat from Discord's file server, or the originals if you turn that on
- Typing in channel list, Message link embeds, View icons, Removal alerts and ReviewDB also show profile pictures and icons from Discord's file server
- Pictures in mentions makes Discord load the small profile picture or role icon of whoever a message mentions, from Discord's file server. Which picture it is comes from what Discord already keeps on your PC
- Typing tweaks makes Discord load the small profile picture of people who are typing where you are, and the list of Keyword notify those of the people in it while it is open, both from Discord's file server
- Pressing the copy button under a text file downloads that file from Discord's file server and copies its text. Nothing is saved
- Download all attachments downloads the files of that message from Discord's file server, after you chose where to save them. Export message saves one message as text. Neither writes anything before you picked a place. Windows treats the saved files as downloads, except on drives that can't store that, such as FAT sticks, and then the message after saving says so

## What stays on your PC

- Message Logger keeps deleted and edited messages for 30 days by default, up to 2,000 per account, in files that are not encrypted. Old ones are only deleted while it is on and that account is open, so turning it off keeps what is there, for as long as it stays off. Clear log deletes everything for the account you have open, and turning off Keep history across restarts deletes it for all accounts. They are other people's words, so think before you share them
- To check the links in kept messages, it also notes the links to other sites in the messages you load or get, with the IDs of message, channel and author, for 30 days in the same way. The same two settings delete them
- It keeps the names and addresses of pictures and files, not the files themselves. They stop loading after a while, when Discord's links to them run out or the files are deleted
- Deleted messages it still shows are also in Discord's own cache. Turning Message Logger off takes them out, so do that before you uninstall
- A log you save to a file is not encrypted either. A log you add from a file stays on this PC, and only its pictures from Discord's file server load
- Removal alerts keeps the IDs, names and picture names of your friends, incoming friend requests, servers and groups, one list per account, in files that are not encrypted. Turning it off deletes the lists. Nobody is told that you compare them
- Custom commands keeps your tags in a file that is not encrypted, also when you turn it off, until you delete them. A tag leaves your PC only as the message you send with it. Discord saves the answers only you see, so Custom commands notes their IDs and takes them out at the next start, or when you turn it off
- Keep current channel has Discord note the place you have open in its own settings on this PC, one per account. In the Shop it also notes what you searched for. After you turn it off, the note is cleared the next time you open something in that account
- Keyword notify keeps your keywords and the last 50 messages that had one, more or fewer if you change that, one list per account, in files that are not encrypted. Turning it off does not delete them. Clear all in the list deletes the messages, and you delete keywords one by one. The IDs of up to 500 matches you removed stay, so they do not come back when Discord loads the message again. It asks Discord for no messages
- Silence users and Reply ping control keep the IDs of the people you pick, also when you turn them off. Nobody is told that you silence them
- Hide media keeps the IDs of what you hid and a copy of the file links and embeds, so it can show them again. The copies stay until you do, also when you turn Hide media off or the message is deleted. Hide messages keeps the IDs of messages, and of the DMs and people you hid, only with Keep messages and DMs hidden after a restart on, otherwise it forgets them when Discord closes. Nobody is told what you hide, but showing hidden messages again can load them from Discord one by one
- Translate keys and the ReviewDB token are kept in files that are not encrypted either, also when you turn the feature off. Logging out of ReviewDB deletes its token, emptying the field deletes a key
- Before an import, Plumecord saves a copy of your settings in `import-backups`, with your Translate keys if you set any. It keeps the last three copies. To remove the keys for good, delete these copies too
- Better sessions keeps the names you give your devices and a number for each device you have seen, one list per account, also when you turn it off. The number is made from the ID Discord has for the device. It reads what Settings, Devices shows and asks Discord for nothing
- Favorite files, GIF names, text rules, the words for Block keywords and the places for Silent typing are kept there too, until you remove them or uninstall
- New login alerts keeps the IDs Discord has for your signed-in devices, one list per account, also when you turn it off. Block Discord analytics, Clean links and Anonymous file names share a count of what they changed, without links or names, until you press Clear in Show what was blocked

### Logs and reports

- Copy Report under General copies your versions and which features are on or not working, and how many plugins of your own are on. The `/debug` command copies your recent Plumecord log, your Windows and Discord version and the list of features you use to your clipboard. Nothing is sent, you choose where to paste it
- `launcher.log` and `runtime.log` can contain IDs of people, servers and messages, names of files and your Windows user name. Read them before you share them, also what `/debug` copied

### Where it is

All of it is in `%LOCALAPPDATA%\Plumecord` and in the `plumecord` folder inside Discord's data folder. When Discord moves its data aside, an older copy of our folder stays in there, next to the new data in a folder with `.unmerged` in its name. Uninstalling deletes all of them if you choose No when asked about keeping your settings. Yes keeps them, also the messages and logins in them.

## Debug shell

The debug shell under General is off. When you turn it on, it listens only on your own PC, and any program there that reads its token can run code in your Discord.
