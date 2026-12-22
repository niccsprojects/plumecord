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

#[test]
fn a_setup_is_smaller_than_what_it_carries_and_holds_the_launcher_once() {
    let exe: Vec<u8> = (0..40_000_u32)
        .flat_map(|n| n.wrapping_mul(0x9E37_79B9).to_le_bytes())
        .collect();
    let assets = BTreeMap::from([
        ("plumecord.exe".to_owned(), exe.clone()),
        (
            "plumecord.dll".to_owned(),
            b"the same words again ".repeat(20_000),
        ),
    ]);
    let setup = pack(&exe, &assets);
    assert!(setup.len() < exe.len() + 10_000, "{}", setup.len());
    assert_eq!(unpack(&setup), Some(assets));
}

#[test]
fn a_length_that_does_not_fit_what_was_packed_is_refused() {
    let assets = BTreeMap::from([("a".to_owned(), vec![7; 1000])]);
    let mut setup = pack(b"MZ", &assets);
    let len = 2 + 8 + 1 + 1;
    for wrong in [999_u64, 1001, u64::MAX] {
        setup[len..len + 8].copy_from_slice(&wrong.to_le_bytes());
        assert_eq!(unpack(&setup), None, "{wrong}");
    }
}
