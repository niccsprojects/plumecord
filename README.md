<div align="center">

<img src=".github/images/logo.svg" alt="" width="72">

# Plumecord

Plumecord adds more than 100 extras to Discord on Windows, like themes, a log of deleted messages and better link previews.

<img src=".github/images/settings.png" alt="Discord with Plumecord's settings open" width="800">

</div>

## First, do you have the new Discord app?

Plumecord only works with it. Discord calls it **Phoenix**. In Discord, open User Settings (the cogwheel), type `Phoenix` in the search and open the result.

| You see | Then |
|---|---|
| **You're using Phoenix** | You have it. Install Plumecord |
| **Switch to Phoenix** | Press it. Discord restarts in the new app. Then install Plumecord |
| Nothing | Discord has not opened it for your account yet. You can only wait |

Right now it is for people with full Nitro, not Nitro Basic or Classic, and for a few others Discord picks. It comes to everybody later, [Discord's page](https://support.discord.com/hc/en-us/articles/45653406599575-How-to-Try-Discord-Phoenix-with-Nitro-Early-Access) names no date. Plumecord can't get it for you.

## Install

<a href="https://github.com/niccsprojects/plumecord/releases/latest/download/Plumecord-Setup.exe"><img src=".github/images/download.svg" alt="Download for Windows" height="56"></a>

1. **Download** the setup with the button
2. **Open** it. If a blue Windows window says it protected your PC, click **More info**, then **Run anyway** ([why?](#windows-warning))
3. **Read** the note in the setup and agree. Discord opens with Plumecord, the first time can take a minute

Then open Discord's settings and look for **Features** under Plumecord Settings. Almost everything is off until you switch it on. New versions install by themselves.

> [!WARNING]
> Client mods are against Discord's Terms of Service, and Discord can see that yours is modified. **It can cost you your account.** If you can't afford to lose it, don't use Plumecord.

This is a beta for Windows 10 and 11 on 64-bit PCs. Things break sometimes, most often after a Discord update. Plumecord is not made by Discord and has nothing to do with it.

## Questions

<a name="windows-warning"></a>
<details>
<summary><b>Why does Windows warn me?</b></summary>

<br>

<img src=".github/images/smartscreen.svg" alt="Drawing of the blue Windows window, with Run anyway marked" width="420">

Windows shows this for every program it has not seen often. A certificate that names the maker costs money each year, and Plumecord has none. Every new version starts from zero again.

The warning does not say that the file is bad, and it does not say that it is good. To be sure you have the real one

- Only download it from this page
- Compare its SHA-256 with the one on the [release page](https://github.com/niccsprojects/plumecord/releases/latest). Open PowerShell in your Downloads folder and run `Get-FileHash .\Plumecord-Setup.exe`

Your browser may hold the file back too. In Edge, click the three dots next to the download, then **Keep**.

If there is no **Run anyway**, Smart App Control or the owner of the PC blocks unknown programs. Please don't turn that off just for Plumecord.

</details>

<details>
<summary><b>I come from Vencord or Equicord</b></summary>

<br>

Plumecord can read your settings from Vencord, Equicord, Vesktop and Equibop and switch on the features it has too. It shows you a list first, and you can undo it under **General**. Your old files stay as they are.

Vencord themes and QuickCSS don't work in the new Discord app.

</details>

<details>
<summary><b>What changes on my PC?</b></summary>

<br>

These things are on from the start, and each has a switch in Plumecord Settings.

| What | Where to turn it off |
|---|---|
| Discord opens with Plumecord when you sign in to Windows | General, Start when you sign in |
| A small helper keeps running and restarts Discord with Plumecord if it opens without it | General, Always start Discord with Plumecord |
| Discord's own updates wait until Plumecord supports the new version | Updates, Wait with Discord updates |
| Plumecord looks for its own signed updates | General, Update Plumecord automatically |
| Plumecord has an icon in the system tray | General, Tray icon |
| The taskbar badge counts only the account you have open | Notifications & Pings, Open account badge |

With the helper switch off, the helper asks once instead of restarting Discord.

Plumecord goes into `%LOCALAPPDATA%\Plumecord`, with shortcuts in the Start menu and on the desktop. Its settings are in a `plumecord` folder inside Discord's data folder. Discord's program files are not changed.

If Plumecord does not support your Discord version yet, Discord starts without it and a message says so.

</details>

<details>
<summary><b>How do I remove it?</b></summary>

<br>

1. Open Windows Settings, then Installed apps, and uninstall Plumecord
2. Let it close Discord if it asks
3. It asks whether to keep your settings, plugins and themes. **No** deletes them. **Yes** also keeps the messages Message Logger saved and your saved logins
4. Unpin Plumecord from the taskbar if you pinned it

Discord, your login and Discord's own data stay. A copy of the uninstaller, `plumecord-uninstall-*.exe`, is left in `%TEMP%` because it can't delete itself. You can delete it.

If Plumecord is not in the list, run `%LOCALAPPDATA%\Plumecord\plumecord.exe --uninstall`.

</details>

<details>
<summary><b>What does it send, and to whom?</b></summary>

<br>

Plumecord has no analytics and no server of its own. By default it asks GitHub for its updates and Discord's update server for the current Discord version. Some features use other services once you turn them on. [PRIVACY.md](PRIVACY.md) lists them all.

Plumecord runs inside Discord and can reach what Discord can reach, also your account. That is why you should only get it from here.

It never sends messages, reacts, joins calls or accepts anything on its own.

</details>

<details>
<summary><b>Can Discord see it?</b></summary>

<br>

Yes. Discord's app checks for mods and knows the engine Plumecord uses by name. Expect Discord to see it, also in its crash reports. Plumecord does not hide itself, does not touch those reports and does not get anybody past Discord's check for the new app.

</details>

<details>
<summary><b>Something is broken</b></summary>

<br>

1. In Discord's settings, open **General** under Plumecord Settings. Below **Something is wrong**, press **Copy Report**. It copies your versions and which features are on, no names, IDs or messages, and nothing is sent
2. Open a [bug report](https://github.com/niccsprojects/plumecord/issues/new?template=bug.yml) and paste it

Check first if it also happens when Discord runs without Plumecord. Please don't report it to Discord if it doesn't. Security problems go to [SECURITY.md](SECURITY.md).

</details>

<details>
<summary><b>Install with PowerShell instead</b></summary>

<br>

```powershell
irm https://github.com/niccsprojects/plumecord/releases/latest/download/install.ps1 | iex
```

It downloads the same setup, checks its hash and Plumecord's signature, and opens it. It needs no administrator rights.

</details>

## For developers

Plumecord runs on the [Sunbird](https://github.com/sunbird-tools/sunbird) engine. [CONTRIBUTING.md](CONTRIBUTING.md) explains the setup. `cargo build` covers the tools and shared crates, the mod itself is built by `cargo xtask dist` on Windows.

Plumecord's own code is under GPL-3.0-or-later, see [LICENSE](LICENSE). Sunbird, its plugins and Plumecord's patches to them are under EUPL-1.2. [CREDITS.md](CREDITS.md) names the people whose work is in here.
