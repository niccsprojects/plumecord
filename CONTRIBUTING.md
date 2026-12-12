# Contributing

Plumecord is a private project in early development. Contributions are welcome once the repository is public; until then this guide describes how the existing work is done.

## Ground rules

- No automation, no access-gate bypass, nothing that reads account state or tokens. Pull requests that cross these lines are closed
- Ported code keeps its licence and its original authors

## Setup

Install [rustup](https://rustup.rs). The pinned nightly toolchain, its components and the `wasm32-unknown-unknown` target install on the first cargo call.

```sh
git clone --recurse-submodules https://github.com/niccsprojects/plumecord
cd plumecord
cargo test --workspace
```

## Before opening a pull request

These are the checks CI runs:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
cargo test --workspace
```

`cargo deny` is installed with `cargo install cargo-deny --version 0.22.3 --locked`, the version CI uses.

## Code style

- Edition 2024, `#![forbid(unsafe_code)]` in every Plumecord crate
- Clippy `pedantic` and `nursery` lints are on for the whole workspace
- No comments in code, doc comments included.
- New dependencies go into `[workspace.dependencies]` in the root `Cargo.toml` and must pass `cargo deny check`. Allowed licences are those compatible with GPL-3.0 and EUPL-1.2

## Commits

Commits follow [Conventional Commits](https://www.conventionalcommits.org) with a short subject and no body:

```
feat(update): reject manifests signed by a revoked key
fix(launcher): handle missing Phoenix install
```

Stage files explicitly. Never commit `.env` files, `*.key` or `*.minisign` files.

## Changes to Sunbird

The vendored Sunbird tree is never edited in place. Changes go into the patch series, stay under EUPL-1.2 and should be written so they can be offered upstream.

## Licence

By contributing you agree that your work is licensed under GPL-3.0-or-later, or EUPL-1.2 for patches to Sunbird.
