# Contributing

During the beta, bug reports help the most. For anything bigger than a small fix, please open an issue first so it can be talked through.

## What won't be merged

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

On Windows, this builds the mod itself, from a commit without open changes.

```sh
cargo xtask dist --channel alpha --version 0.1.0-dev.1 --serial 1
```

## Before a pull request

`cargo deny` needs `cargo install cargo-deny --locked` once.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
cargo test --workspace
cargo xtask module check
```

Please run these yourself. GitHub runs them too, and the tests of the modules, once the maintainer has looked at your pull request and started them. Until then it shows no result.

## Trying the newest code

GitHub makes a [test build](https://github.com/niccsprojects/plumecord/actions/workflows/test-build.yml) from each change on `main` that ends up in Plumecord. Open the newest green run, sign in to GitHub and download it at the bottom of the page. Unpack it, quit Discord and open `plumecord-test.exe`. It isn't finished and can break. Your normal Plumecord and its settings stay as they are, and you're back on them once you quit Discord and open it as always.

## Code style

- No `unsafe` in `crates/` and `modules/`, the checks refuse it
- No comments in the Rust code of `crates/` and `modules/`. In patches, `unsafe` blocks have a `SAFETY` comment as in Sunbird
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

Unlike other commits, a patch has a body with one line, `Copyright 2026 Plumecord contributors. Licensed under EUPL-1.2.`

## Commits

One line after [Conventional Commits](https://www.conventionalcommits.org), at most 80 characters, no body.

```
fix(launcher): handle a missing Discord install
```

## Versions

New features raise the middle number, like 0.1.0 to 0.2.0. A version that only has fixes or adds a new Discord version raises the last one, like 0.1.0 to 0.1.1. 1.0.0 comes when the maintainer thinks Plumecord is ready for it.

## Licence

Your work is licensed under GPL-3.0-or-later, or under EUPL-1.2 for patches to Sunbird.
