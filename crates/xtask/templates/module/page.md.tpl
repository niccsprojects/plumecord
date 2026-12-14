# {{name}}

The `{{slug}}` module. Its toggles, risk labels and grants live in `modules/{{slug}}/module.toml`, and `build.rs` turns them into the `Toggle` enum and the `host` helpers that `src/lib.rs` uses.

## Toggles

Each shipped toggle backed by the module needs an arm in `enable` in `src/lib.rs`. Planned toggles stay out of the code until they ship. Toggles backed by a Sunbird plugin need no code here.

## Tests

`tests/harness.rs` runs on Sunbird's plugin harness as module `{{crate}}` of `tools/module-harness/tests/modules.rs`. Run it on Linux or macOS with

```
cargo xtask module test {{slug}}
```
