# Security policy

## Reporting a vulnerability

Report security problems privately through [GitHub security advisories](https://github.com/niccsprojects/plumecord/security/advisories/new). Do not open a public issue, pull request or discussion for them.

Useful details in a report:

- Affected component (installer, launcher, update channel, a module, the vendored Sunbird tree)
- Plumecord version and Discord build
- Steps to reproduce or a proof of concept
- The impact you expect

You get a first response within seven days. Fixes ship as a signed release, and the advisory is published once users have had time to update. Reporters are credited unless they ask not to be.

## Scope

In scope:

- Bypassing update signature, hash or version checks, including downgrades
- A plugin gaining permissions without the consent dialog
- Any path that exposes the Discord token or account data to a plugin or to the network
- Code execution through themes, imported Vencord settings or plugin manifests
- Issues in the vendored Sunbird tree that Plumecord ships

Out of scope:

- Discord's own client or servers. Report those to Discord
- Accounts flagged for using a client mod. That is a Terms of Service matter, not a vulnerability
- SmartScreen warnings on unsigned 1.0 builds. These are expected and documented

Issues that also affect upstream Sunbird are passed on to its maintainers with the reporter's consent.

## Supported versions

Only the latest release gets security fixes.

## Release signing

Releases are signed offline with an ed25519 key in minisign format. The public keys, a primary and an offline backup, are pinned in the launcher, the runtime and the install scripts. Signing keys are never stored in this repository, in CI or in environment variables.
