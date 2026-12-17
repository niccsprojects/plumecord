use xtask::tokens::mana_table;

#[test]
fn finds_the_mana_table_in_a_binary() {
    let json = "{\n  \"name\": \"Mana\",\n  \"themes\": [{\"id\": \"dark\", \"colors\": {\"text-default\": \"#ffffffff\"}}]\n}";
    let mut bytes = vec![0_u8, 0xff, b'{', b'"', 7, 0x80];
    bytes.extend_from_slice(json.as_bytes());
    bytes.extend_from_slice(&[0, 0xfe, b'}', b'{', 3]);
    let table = mana_table(&bytes).unwrap();
    assert_eq!(table["name"], "Mana");
    assert_eq!(table["themes"][0]["colors"]["text-default"], "#ffffffff");
}

#[test]
fn no_table_is_none() {
    assert!(mana_table(b"\0\x01{\"name\": \"Mana\"}\xff").is_none());
    assert!(mana_table(b"{\n  \"name\": \"Mana\", \"themes\": [").is_none());
    assert!(mana_table(&[]).is_none());
}
