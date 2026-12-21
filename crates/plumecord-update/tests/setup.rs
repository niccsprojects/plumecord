use std::collections::BTreeMap;

use plumecord_update::setup::{pack, unpack};

#[test]
fn a_setup_carries_its_assets_after_the_exe_and_a_plain_exe_carries_none() {
    let exe = b"MZ launcher".to_vec();
    let assets = BTreeMap::from([
        ("manifest.json".to_owned(), b"{}".to_vec()),
        ("manifest.json.minisig".to_owned(), b"sig".to_vec()),
        ("plugins_2Fempty.wasm".to_owned(), Vec::new()),
    ]);
    let setup = pack(&exe, &assets);
    assert!(setup.starts_with(&exe));
    assert_eq!(unpack(&setup), Some(assets));
    assert_eq!(unpack(&exe), None);
    assert_eq!(unpack(b""), None);
    assert_eq!(unpack(&setup[..setup.len() - 1]), None);
    let mut cut = setup[..exe.len() + 4].to_vec();
    cut.extend(&setup[setup.len() - 16..]);
    assert_eq!(unpack(&cut), None);
    assert_eq!(unpack(&pack(&exe, &BTreeMap::new())), Some(BTreeMap::new()));
}
