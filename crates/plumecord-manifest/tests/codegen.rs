use plumecord_manifest::{codegen, parse};

const MANIFEST: &str = r#"
id = "privacy-shield"
name = "Privacy Shield"
summary = "Keeps Discord from \"watching\" you"
tier = "P0"
version = "1.2.3"
authors = ["Ana", "Ben"]
grants = ["discord_write", "gateway"]

[[toggle]]
id = "NoRPC"
title = "Hide what you play"
description = "Say \"hi\" to nobody at all."
shows = "Nothing on screen, from the moment it is on."
risk = ["reads-data", "sends-requests"]
default = true
status = "shipped"

[[toggle]]
id = "QuietTyping"
title = "Quiet typing"
description = "Hides your typing indicator."
shows = "A keyboard button in the chat bar."
risk = ["reads-data", "sends-requests"]
default = false
status = "shipped"

[[toggle]]
id = "LaterToggle"
title = "Later"
description = "Planned"
risk = ["reads-data", "sends-requests"]
default = false
status = "planned"

[[toggle]]
id = "NoTrack"
title = "Bundled"
description = "Backed by a Sunbird plugin."
shows = "Wherever the plugin draws it."
risk = ["sends-requests"]
default = false
status = "shipped"
backend = { sunbird-plugin = { name = "no-telemetry", grants = ["discord_write"] } }
"#;

fn generated() -> String {
    codegen(&parse(MANIFEST).unwrap())
}

#[test]
fn codegen_emits_one_variant_per_shipped_module_toggle() {
    let code = generated();
    assert!(code.contains("pub enum Toggle {"));
    assert!(code.contains("#[derive(Clone, Copy, PartialEq, Eq, Debug)]"));
    assert!(code.contains("impl ::plumecord_sdk::ToggleSet for Toggle {"));
    assert!(code.contains("const ALL: &'static [Self] = &[Self::NoRPC, Self::QuietTyping];"));
    assert!(code.contains("Self::NoRPC => \"NoRPC\","));
    assert!(code.contains("matches!(self, Self::NoRPC)"));
    assert!(code.contains("key: \"QuietTyping\".to_owned()"));
    assert!(code.contains("default: false"));
    assert!(!code.contains("LaterToggle"));
    assert!(!code.contains("NoTrack"));
    assert!(!code.contains("no-telemetry"));
}

#[test]
fn codegen_escapes_quotes_in_text() {
    let code = generated();
    assert!(code.contains(
        r#"Some("Say \"hi\" to nobody at all. Nothing on screen, from the moment it is on.".to_owned())"#
    ));
    assert!(code.contains(r#"description: "Keeps Discord from \"watching\" you""#));
}

#[test]
fn codegen_macro_carries_grants_and_version() {
    let code = generated();
    assert!(code.contains("macro_rules! module {"));
    assert!(
        code.contains("$(tags: $tags:path,)? $(settings: $settings:ident,)? impl $($rest:tt)*")
    );
    assert!(code.contains(
        "#[::sunbird_sdk::plugin($(tags: $tags,)? $(settings: $settings,)? grants: [gateway, discord_write], "
    ));
    assert!(code.contains("version: \"1.2.3\""));
    assert!(code.contains("author: \"Ana, Ben\""));
}

#[test]
fn a_module_with_a_toggle_on_by_default_starts_by_default() {
    assert!(generated().contains("enabled: true)]"));
}

#[test]
fn a_planned_toggle_on_by_default_does_not_start_the_module() {
    let manifest = MANIFEST
        .replace("default = true", "default = false")
        .replace(
            "default = false\nstatus = \"planned\"",
            "default = true\nstatus = \"planned\"",
        );
    assert!(codegen(&parse(&manifest).unwrap()).contains("enabled: false)]"));
}

#[test]
fn codegen_without_shipped_toggles_still_compiles_shape() {
    let manifest = MANIFEST.replace("\"shipped\"", "\"planned\"");
    let code = codegen(&parse(&manifest).unwrap());
    assert!(code.contains("pub enum Toggle {}"));
    assert!(code.contains("const ALL: &'static [Self] = &[];"));
    assert!(code.contains("match self {}"));
}

#[test]
fn native_toggles_are_not_generated() {
    let manifest = format!(
        "{MANIFEST}\n[[toggle]]\nid = \"ImageZoom\"\ntitle = \"Image zoom\"\ndescription = \"\"\n\
         shows = \"Open an image, then press Zoom In in the media viewer.\"\n\
         risk = [\"cosmetic\"]\ndefault = false\nstatus = \"native\"\n"
    );
    let code = codegen(&parse(&manifest).unwrap());
    assert!(!code.contains("ImageZoom"));
    assert!(code.contains("const ALL: &'static [Self] = &[Self::NoRPC, Self::QuietTyping];"));
}
