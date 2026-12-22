# Contributing

Bug reports help most during the beta. Please open an issue before you write anything larger than a small fix.

## Not accepted

- Anything that sends, reacts, joins or accepts without a direct action by the user
- Anything that gets around Discord's access checks or hides Plumecord from Discord
- Anything that reads the Discord token
- Ported code without its licence, source and authors

## Setup

Install [rustup](https://rustup.rs). It gets the pinned toolchain on the first cargo call.

```sh
git clone --recurse-submodules https://github.com/niccsprojects/plumecord
cd plumecord
cargo test --workspace
```

That covers `crates/`. Modules also need clang and `wasm-opt` from Binaryen. The launcher and the runtime build only on Windows, with the C++ tools of Visual Studio and clang.

## Before a pull request

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
cargo test --workspace
cargo xtask module check
```

Please run these yourself. The checks on GitHub are started by hand, so a pull request without a result is normal.

## Code

- `#![forbid(unsafe_code)]` in `crates/`, `#![deny(unsafe_code)]` in `modules/`
- No comments in the Rust code of `crates/` and `modules/`
- New dependencies must pass `cargo deny check`
- A feature after another mod's plugin names the plugin and its authors as `upstream` in `module.toml`

## Changes to Sunbird

`vendor/sunbird` is never edited in place. Changes are patches in `patches/sunbird` and stay under EUPL-1.2.

```sh
cargo xtask sunbird apply --tree mychange
cargo xtask sunbird export --tree mychange
cargo xtask sunbird drop --tree mychange
```

Edit and commit in `target/tree-mychange` between the first two. A patch taken from Sunbird keeps its author, names that author's copyright and says what was changed.

## Commits

One line after [Conventional Commits](https://www.conventionalcommits.org), at most 80 characters, no body.

```
fix(launcher): handle a missing Discord install
```

## Licence

Your work is licensed under GPL-3.0-or-later, or under EUPL-1.2 for patches to Sunbird.
