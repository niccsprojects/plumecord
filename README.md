# Plumecord

A client mod distribution for Phoenix, Discord's native Rust desktop client. Plumecord ships one installer, a curated set of plugins merged into modules, theme support and a signed update channel. It runs on the [Sunbird](https://github.com/sunbird-tools/sunbird) engine.

Plumecord is in early development and not ready for use.

## What it is

- One settings page per module, with each original plugin as a toggle inside it
- One-click import of an existing Vencord or Equicord setup
- Updates accepted only when the ed25519 signature, the file hashes and the version check out
- Risk labels on every toggle and a consent dialog before any third-party plugin runs

## What it is not

- A way into Phoenix. Plumecord works once Discord has given your account Phoenix and adds nothing to the access gate
- An automation tool. No plugin sends messages, reacts, joins voice or accepts anything on its own
- A way to hide from Discord. Plumecord does not touch how Phoenix reports client mods

Client mods are against Discord's Terms of Service. Use Plumecord knowing that.

## Building

Plumecord is a Cargo workspace. The toolchain is pinned in `rust-toolchain.toml` and rustup installs it on the first cargo call.

```sh
cargo build --workspace
cargo test --workspace
cargo xtask --help
```

## Documentation

- [Contributing](CONTRIBUTING.md)
- [Security policy](SECURITY.md)

## Licence

Plumecord's own code is licensed under GPL-3.0-or-later, see [LICENSE](LICENSE). Patches to the vendored Sunbird tree stay under EUPL-1.2, Sunbird's licence. Ported Vencord and Equicord plugins keep their original authors in their metadata.
