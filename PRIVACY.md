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
| github.com | Looks for a signed Plumecord update at each start, then ten minutes after you sign in to Windows and every four hours | A plain download request | Updates, Update Plumecord automatically |
| updates.discord.com | Asks for the current Discord version, at most once an hour | Your Discord channel (Stable, PTB or Canary), `win` and `x64` | Updates, Wait with Discord updates |

Discord keeps sending what it always sends. Its client checks for mods, and its sign-in data and crash reports have fields for the result. Crash reports go to Discord's account at sentry.io. Plumecord does not block or change any of this. Block Discord analytics only stops analytics events and performance reports. The few events badges count, about games you play and your streams, still go out until you turn off Keep badge progress.

## Features that use other services

Each of these is contacted only after you turn the feature on.

| Feature | Service | What it gets |
|---|---|---|
| Translate | Google by default, translate-pa.googleapis.com | The text of each message you translate. In channels you list for it, every new message, also from other people. With Auto translate on, every message you send, before it goes out, and every one you preview |
| Translate with Kagi | translate.kagi.com | The same text and your Kagi session token. Without a token or when Kagi's quota is used up, the text goes to Google |
| Translate with DeepL | api.deepl.com or api-free.deepl.com | The same text and your DeepL key. Without a key or when DeepL's quota is used up, the text goes to Google |
| DeArrow | sponsor.ajay.app and dearrow-thumb.ajay.app | The ID of each YouTube video in a message Discord loads or gets, also in channels you don't have open, or only of those you pick if you turn DeArrow by default off |
| ReviewDB | manti.vendicated.dev | See below |
| Badges from other mods | badges.equicord.org | A request for the full badge list when Discord starts or you open a profile, if the last one is older than six hours, never for a single person |
| Badge pictures | equicord.org, badges.vencord.dev, gb.obamabot.me, nekocord.dev, codeberg.org, paicord.llsc12.me | A request for the picture when you open a profile with such a badge |
| Emoji set | mwittrien.github.io | The name of each emoji the first time it is drawn |
| Search engine | The search engine you pick, or the address you enter | The text you search for, opened in your browser, when you press the row |
| Reverse image search | Google Lens, Yandex, SauceNAO, IQDB, Bing, TinEye or ImgOps, all of them with All | The image's link, opened in your browser |
| Linked accounts on profiles | The site of the account, like steamcommunity.com | The address of its page, opened in your browser when you press the icon |
| Fix social embeds | The mirror you pick, at first fixupx.com, toinstagram.com and tnktok.com | Nothing from Plumecord. Discord asks the mirror for the preview. Everyone who opens the link goes through it, so it sees the post, their IP address and their browser, and then sends them on to the original. The mirrors in the list were checked on 25 December 2026, and none of them loaded trackers on the way through. A site you type in yourself can do what it wants |
| Lyrics | lrclib.net | Title, artist, album and length of each song that plays while the lyrics are open, or of every song if you let the sung line show in the panel. What plays in a browser, in a site installed as an app from the browser or in a chat app, and every video, is looked up only after you press Look Up Lyrics. These requests name Plumecord with its version |
| Lyrics | GitHub, the AMLL lyrics database | A request for its list, once a week, and for the file of a song found in it, so GitHub can see which song that is. These requests name Plumecord with its version |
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
- Message link embeds loads messages that a new or loaded message links to. Message tooltips loads the message a link or reply is about once you point at it, and so does Load missing replies with the original of a reply. All three together ask at most once a second, once per message, and only in channels you can read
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
- Permissions viewer reads only what Discord already keeps on your PC. While its window is open it loads the role icons and profile pictures it lists from Discord's file server, and the windows of Name colors and Time zones those of the people in them
- The log window of Message Logger loads the profile pictures and up to four pictures of each message it lists from Discord's file server, while it is open
- Full quality images loads larger copies of the pictures in chat from Discord's file server, or uncompressed ones if you turn that on
- Typing in channel list, Message link embeds, View icons, Removal alerts and ReviewDB also show profile pictures and icons from Discord's file server
- Pictures in mentions makes Discord load the small profile picture or role icon of whoever a message mentions, from Discord's file server. Which picture it is comes from what Discord already keeps on your PC
- Typing tweaks makes Discord load the small profile picture of people who are typing where you are, and the lists of Keyword notify and Private names those of the people in them while they are open, all from Discord's file server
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
- Name colors keeps the IDs of the people you pick a color for and that color, for all your accounts, in a file that is not encrypted, until you reset them. Nobody is told
- Time zones keeps the IDs of the people you pick and their time zone in the same way, until you remove them. The times come from Windows, nothing is looked up online
- Silence users and Reply ping control keep the IDs of the people you pick, also when you turn them off. Nobody is told that you silence them
- Your own sounds copies each file you pick into its folder on this PC and keeps its name, also when you turn the feature off. Remove File deletes the copy. Nothing is uploaded, only you hear them
- Own folder icons keeps a small copy of each picture you pick in its folder on this PC, also when you turn the feature off. Remove Icon deletes the copy. Nothing is uploaded, only you see them
- Hide servers keeps the IDs of the servers and folders you hide, one list per account, also when you turn it off, until you show them again. To notice new mentions there it reads the counts Discord already has on this PC. Nobody is told
- Streamer mode while you stream keeps your account's ID in a file while it holds Discord's streamer mode on, so it can turn it off again even after a crash. Discord saves its own setting as always
- Message preview shows your text only to you. If Discord closes while a preview is open, it can stay in the chat on this PC until you dismiss it
- Ignore calls keeps the IDs of the people and chats you pick, also when you turn it off, until you take them off the list. Nobody is told
- Hide media keeps the IDs of what you hid and a copy of the file links and embeds, so it can show them again. The copies stay until you do, also when you turn Hide media off or the message is deleted. Hide messages keeps the IDs of messages, and of the DMs and people you hid, only with Keep messages and DMs hidden after a restart on, otherwise it forgets them when Discord closes. Nobody is told what you hide, but showing hidden messages again can load them from Discord one by one
- Translate keys and the ReviewDB token are kept in files that are not encrypted either, also when you turn the feature off. Logging out of ReviewDB deletes its token. Emptying the field deletes a key here, older copies of your settings can still hold it, see the next point
- Before an import, loading a settings file, Go Back and Turn everything off, Plumecord copies your settings so you can go back. It keeps the last three copies, not encrypted, with your Translate keys and the IDs in your lists. All but the ones from an import also hold your keywords and your own commands. What you delete later stays in those copies until newer ones replace them
- Configs keep your features, settings, keywords, own commands and themes on this PC. Export writes one of them to the place you pick, not encrypted. Entries that look like a login or key and lists of people and chats stay out of both. Folders of this PC and wallpapers stay out of the file. Words you typed, like those for Block keywords, are in it, so read it before you share it
- Better sessions keeps the names you give your devices and a number for each device you have seen, one list per account, also when you turn it off. The number is made from the ID Discord has for the device. It reads what Settings, Devices shows and asks Discord for nothing
- Music panel reads the song, its cover and how far it has played from the media controls of Windows, for every player listed there. None of it is saved or written to a log, and nothing is sent, except what Lyrics looks up once you turn that on
- Colors of the song, a choice for the wallpaper, reads the same media controls while it is on, takes its colors from the cover on your PC and saves nothing
- Lyrics keeps the words of the last 200 songs in files that are not encrypted, until you press Clear or newer ones replace them. The names of the files don't show the songs. The words belong to their writers and publishers, Plumecord doesn't own them and gives nobody rights to them. It also keeps the timing you set for a song and for each headphone or speaker
- Private names keeps the names you give people, with their IDs and their own names, for all accounts on this PC, in a file that is not encrypted, also when you undo them or turn it off. Discord's cache on this PC and messages Message Logger keeps can have them too. The kept list is how a log you save or copy and the data in View raw show people's own names instead, or none where Plumecord doesn't know them. Nobody is told, and the names are not sent
- Favorite files, GIF names, text rules, the words for Block keywords and the places for Silent typing are kept there too, until you remove them or uninstall
- New login alerts keeps the IDs Discord has for your signed-in devices, one list per account, also when you turn it off. Block Discord analytics, Clean links and Anonymous file names share a count of what they changed, without links or names, until you press Clear in Show what was blocked

### Logs and reports

- Copy Report under General copies your versions and which features are on or not working, and how many plugins of your own are on. The `/debug` command copies your recent Plumecord log, your Windows and Discord version and the list of features you use to your clipboard. Nothing is sent, you choose where to paste it
- `launcher.log` and `runtime.log` can contain IDs of people, servers and messages, names of files and your Windows user name. Read them before you share them, also what `/debug` copied

### Where it is

All of it is in `%LOCALAPPDATA%\Plumecord` and in the `plumecord` folder inside Discord's data folder. When Discord moves its data aside, an older copy of our folder stays in there, next to the new data in a folder with `.unmerged` in its name. Uninstalling always deletes `%LOCALAPPDATA%\Plumecord`. For the folders in Discord's data it asks. Keep My Settings leaves them there, also the messages and logins in them, and Delete Everything deletes them all.

## Debug shell

The debug shell under General is off. When you turn it on, it listens only on your own PC, and any program there that reads its token can run code in your Discord.
