# Security

## Report a problem

Use a [private advisory](https://github.com/niccsprojects/plumecord/security/advisories/new). Please don't open a public issue for it.

Helpful to know:

- Which part it is (setup, launcher, updates, a feature, the Sunbird engine)
- Your Plumecord and Discord versions
- The steps, and what an attacker could do with it

One person maintains Plumecord in their free time. Expect a first answer within a week. A fix ships as a signed release and the advisory is published after it. You are credited unless you don't want that.

## What counts

- Getting past the signature, hash or version checks of the updater
- A plugin that can do more than its dialog said
- Any way for a plugin, theme or import to get at the Discord token
- Running code through a theme, imported settings or a plugin file
- Problems in Sunbird as Plumecord ships it. With your consent they are passed on to Sunbird

## What does not

- Discord's own client and servers. Reproduce it without Plumecord, then report it to Discord
- Warnings or bans by Discord for using a client mod
- SmartScreen's warning about the setup, which has no paid certificate

Only the latest release gets fixes.

## How releases are signed

Every release has a list of its files with their SHA-256, signed with an ed25519 key in minisign format. The launcher carries the public keys. It refuses files that don't match, older releases and unknown keys, and the setup goes through the same check. The secret keys are not in this repository.

This protects updates, not your first download. For that, compare the setup's SHA-256 with the release page.
