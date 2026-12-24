# Plumecord

Plumecord is a client mod for Discord's native Windows client, the one written in Rust that Discord calls Phoenix. It adds switches to Discord's settings for things like deleted messages, themes, link cleaning, GIFs and voice channels. It runs on the [Sunbird](https://github.com/sunbird-tools/sunbird) engine.

This is a beta for Windows 10 and 11 on 64-bit PCs. Things will break, most often after a Discord update. Plumecord is unofficial and not affiliated with Discord.

## Read this first

- Client mods are against Discord's Terms of Service. Using Plumecord can cost you your account
- Discord's client checks for mods and knows the Sunbird engine by name. Expect Discord to see that yours is modified, also in its crash reports. Plumecord does not hide itself and does not touch those reports
- Plumecord runs inside Discord and can reach what Discord can reach. Only get it from this repository
- If you can't afford to lose the account, don't use it

## Install

You need Discord's native client. The older Discord app does not work with Plumecord, and Plumecord can't give you the native client if Discord has not offered it to your account.

1. Download `Plumecord-Setup.exe` from the [latest release](https://github.com/niccsprojects/plumecord/releases/latest)
2. Compare its SHA-256 with the one on the release page, in PowerShell with `Get-FileHash .\Plumecord-Setup.exe`
3. Open it. The setup has no paid Windows certificate, so SmartScreen warns about an unknown publisher. If the hash matches, choose More info, then Run anyway
4. Read the note about Discord's terms and choose OK or Cancel
5. Discord opens with Plumecord. The first start can take a while. The settings are in User Settings under Plumecord Settings

## What changes on your PC

Almost every feature starts off. These things are on from the start, and each has a switch.

| What | Where to turn it off |
|---|---|
| Discord opens with Plumecord when you sign in to Windows | General, Start when you sign in |
| A small helper keeps running and restarts Discord with Plumecord if it opens without it | General, Always start Discord with Plumecord |
| Discord's own updates wait until Plumecord supports the new version | Updates, Wait with Discord updates |
| Plumecord looks for its own signed updates at each start | General, Update Plumecord automatically |
| Plumecord has an icon in the system tray | General, Tray icon |
| The taskbar badge counts only the account you have open | Notifications & Pings, Open account badge |

With the helper switch off, the helper asks once instead of restarting Discord. Plumecord goes into `%LOCALAPPDATA%\Plumecord` with shortcuts in the Start menu and on the desktop. Its settings are in a `plumecord` folder inside Discord's data folder. Discord's program files are not changed.

If a Discord version is not supported yet, Discord starts without Plumecord and a message says so.

## Remove it

1. Uninstall Plumecord in Windows Settings under Installed apps
2. Let it close Discord if it asks
3. Choose No when it asks whether to keep your settings, plugins and themes. Yes also keeps the messages Message Logger saved and your saved logins
4. Unpin Plumecord from the taskbar if you pinned it
5. Delete `plumecord-uninstall-*.exe` in `%TEMP%`, a copy of the uninstaller that can't delete itself

If the entry is missing, run `%LOCALAPPDATA%\Plumecord\plumecord.exe --uninstall`. Discord, your login and Discord's own data stay.

## What leaves your PC

Plumecord has no analytics and no server of its own. By default it contacts GitHub for its updates and Discord's update server for the current Discord version. Some features use other services once you turn them on. [PRIVACY.md](PRIVACY.md) lists them all.

## What it does not do

- Send messages, react, join voice or accept anything on its own
- Get you past Discord's access check for the native client
- Hide from Discord

## Coming from Vencord or Equicord

Plumecord can read your Vencord, Equicord, Vesktop or Equibop settings and turn on the features it also has. It shows a list first, and you can undo it under General. Vencord themes and QuickCSS don't work in the native client. Your old files stay as they are.

## Bugs

Open an [issue](https://github.com/niccsprojects/plumecord/issues). First check that the bug is gone when Discord runs without Plumecord, and don't report it to Discord otherwise. The `/debug` command copies the recent log and your versions to your clipboard. Logs can contain user IDs, names of files and your Windows user name, so read them before you post them. Security problems go to [SECURITY.md](SECURITY.md).

## Building

[CONTRIBUTING.md](CONTRIBUTING.md) explains the setup. `cargo build` covers the tools and shared crates. The mod itself is built by `cargo xtask dist` on Windows.

## Licence

Plumecord's own code is under GPL-3.0-or-later, see [LICENSE](LICENSE). Sunbird, its plugins and Plumecord's patches to them are under EUPL-1.2. [CREDITS.md](CREDITS.md) names the people whose work is in here.
