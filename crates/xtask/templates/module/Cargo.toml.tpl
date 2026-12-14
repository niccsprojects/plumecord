[package]
name = "{{slug}}"
version = "0.1.0"
edition = "2024"
license = "GPL-3.0-or-later"
publish = false
autotests = false

[lib]
crate-type = ["cdylib"]

[dependencies]
plumecord-sdk.workspace = true
sunbird-sdk.workspace = true

[build-dependencies]
plumecord-manifest.workspace = true

[lints]
workspace = true
