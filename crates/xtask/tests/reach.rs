use std::collections::{BTreeMap, BTreeSet};

use plumecord_manifest::Grant;
use xtask::reach::{check_reach, component_reach, implied, mentioned};

fn leb(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let byte = u8::try_from(value & 0x7f).unwrap();
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn section(id: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb(payload.len(), out);
    out.extend_from_slice(payload);
}

fn component(imports: &[&str], nested: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = b"\0asm\x0d\x00\x01\x00".to_vec();
    section(7, &[1, 0x42, 0], &mut bytes);
    let mut payload = Vec::new();
    leb(imports.len(), &mut payload);
    for name in imports {
        payload.push(0);
        leb(name.len(), &mut payload);
        payload.extend_from_slice(name.as_bytes());
        payload.extend_from_slice(&[0x05, 0]);
    }
    section(10, &payload, &mut bytes);
    if let Some(inner) = nested {
        section(4, inner, &mut bytes);
    }
    bytes
}

#[test]
fn reads_the_grants_of_the_outer_imports() {
    let inner = component(&["sunbird:plugin/http@0.1.0"], None);
    let outer = component(
        &[
            "sunbird:plugin/host@0.1.0",
            "sunbird:plugin/stores@0.1.0",
            "sunbird:plugin/discord@0.1.0",
            "sunbird:plugin/discord-write@0.1.0",
        ],
        Some(&inner),
    );
    assert_eq!(
        component_reach(&outer).unwrap(),
        BTreeSet::from([Grant::Gateway, Grant::DiscordRead, Grant::DiscordWrite])
    );
    assert_eq!(
        component_reach(&inner).unwrap(),
        BTreeSet::from([Grant::Http])
    );
}

#[test]
fn refuses_an_import_the_host_does_not_link() {
    let bytes = component(&["wasi:cli/environment@0.2.0"], None);
    assert!(component_reach(&bytes).unwrap_err().contains("wasi:cli"));
    assert!(component_reach(b"not wasm").is_err());
}

#[test]
fn write_and_rewrite_carry_what_they_build_on() {
    assert_eq!(
        implied(BTreeSet::from([Grant::Rewrite, Grant::DiscordWrite])),
        BTreeSet::from([
            Grant::Gateway,
            Grant::Rewrite,
            Grant::DiscordRead,
            Grant::DiscordWrite
        ])
    );
    assert_eq!(
        implied(BTreeSet::from([Grant::Messages])),
        BTreeSet::from([Grant::Messages])
    );
}

#[test]
fn fails_when_a_component_reaches_other_than_declared() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("logger.wasm"),
        component(
            &[
                "sunbird:plugin/gateway@0.1.0",
                "sunbird:plugin/rewrite@0.1.0",
            ],
            None,
        ),
    )
    .unwrap();
    let exact = BTreeMap::from([(
        "logger".to_owned(),
        BTreeSet::from([Grant::Gateway, Grant::Rewrite]),
    )]);
    assert_eq!(check_reach(&exact, &[], dir.path()).unwrap(), 1);
    let narrow = BTreeMap::from([("logger".to_owned(), BTreeSet::from([Grant::Rewrite]))]);
    let err = check_reach(&narrow, &[], dir.path())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains(
            "logger: declares grants [rewrite] but its component reaches [gateway, rewrite]"
        ),
        "{err}"
    );
    let wide = BTreeMap::from([(
        "logger".to_owned(),
        BTreeSet::from([Grant::Gateway, Grant::Rewrite, Grant::Http]),
    )]);
    assert!(check_reach(&wide, &[], dir.path()).is_err());
    let absent = BTreeMap::from([("gone".to_owned(), BTreeSet::new())]);
    assert_eq!(check_reach(&absent, &[], dir.path()).unwrap(), 0);
    assert!(
        check_reach(&absent, &["gone".to_owned()], dir.path())
            .unwrap_err()
            .to_string()
            .contains("gone: no")
    );
}

#[test]
fn finds_the_interfaces_a_source_names() {
    let source = "use crate::sunbird::plugin::discord_write::send;\nuse sunbird::plugin::stores::sql;\nuse sunbird::plugin::ui::toast;\nuse exports::sunbird::plugin::messages_handler::Verdict;\n";
    assert_eq!(
        mentioned(source),
        BTreeMap::from([
            ("discord_write".to_owned(), Grant::DiscordWrite),
            ("stores".to_owned(), Grant::Gateway),
        ])
    );
}
