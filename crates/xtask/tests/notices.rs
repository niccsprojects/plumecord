use std::fs;
use std::path::Path;

use xtask::notices::{DATA, data};

#[test]
fn every_notice_of_our_data_names_its_licence_and_text() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for file in DATA {
        let notices = data(&fs::read_to_string(root.join(file)).unwrap()).unwrap();
        assert!(!notices.is_empty(), "{file}");
    }
}
