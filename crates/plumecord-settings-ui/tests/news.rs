mod common;

use common::index;
use plumecord_settings_ui::news::Known;

fn ids(known: &Known) -> Vec<&str> {
    known.new.iter().map(String::as_str).collect()
}

#[test]
fn the_first_start_knows_everything_and_calls_nothing_new() {
    let known = Known::after_start(None, "0.1.0", &index());
    assert_eq!(known.features.len(), 5, "planned ones are not there yet");
    assert!(known.new.is_empty());
}

#[test]
fn an_update_names_what_it_brought_until_the_next_one() {
    let index = index();
    let mut before = Known::after_start(None, "0.1.0", &index);
    before.features.remove("ReadAll");
    before.features.insert("GoneSince".to_owned());
    let updated = Known::after_start(Some(before), "0.2.0", &index);
    assert_eq!(ids(&updated), ["ReadAll"]);
    let again = Known::after_start(Some(updated.clone()), "0.2.0", &index);
    assert_eq!(again, updated, "a restart keeps it");
    let next = Known::after_start(Some(again), "0.3.0", &index);
    assert!(next.new.is_empty());
    assert!(
        next.features.contains("GoneSince"),
        "a feature that comes back is not new"
    );
}

#[test]
fn a_damaged_file_starts_over_without_calling_everything_new() {
    assert_eq!(Known::parse(b"{"), None);
    let known = Known::after_start(None, "0.1.0", &index());
    assert_eq!(Known::parse(&known.json()), Some(known));
}
