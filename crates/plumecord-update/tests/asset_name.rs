use plumecord_update::{SafePath, asset_name};

fn name(path: &str) -> String {
    asset_name(&path.parse::<SafePath>().unwrap())
}

#[test]
fn keeps_plain_names() {
    assert_eq!(name("plumecord.exe"), "plumecord.exe");
    assert_eq!(name("no-telemetry.wasm"), "no-telemetry.wasm");
}

#[test]
fn flattens_nested_paths() {
    assert_eq!(name("plugins/hello.js"), "plugins_2Fhello.js");
    assert_eq!(name("a_b/c d.js"), "a_5Fb_2Fc_20d.js");
}

#[test]
fn escapes_every_utf8_byte_outside_the_plain_set() {
    assert_eq!(
        name("plugins/\u{e9}t\u{e9}.js"),
        "plugins_2F_C3_A9t_C3_A9.js"
    );
}
