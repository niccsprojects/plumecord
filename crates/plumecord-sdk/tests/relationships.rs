use plumecord_sdk::{Relationship, Relationships};

const ME: u64 = 1;

fn person(user: u64, kind: u64, ignored: bool) -> Relationship {
    Relationship {
        user,
        kind,
        ignored,
        ..Relationship::default()
    }
}

fn blocked(known: &Relationships) -> Vec<u64> {
    known
        .iter()
        .filter(|one| one.blocked())
        .map(|one| one.user)
        .collect()
}

#[test]
fn a_new_session_or_account_forgets_old_changes() {
    let mut known = Relationships::new();
    assert!(!known.knows(None) && !known.knows(Some(ME)));
    known.store(ME, []);
    known.change(person(7, 2, false));
    known.signed_in(ME, [person(8, 2, false)]);
    assert_eq!(blocked(&known), [8]);

    known.change(person(9, 2, false));
    known.store(2, [person(3, 0, true)]);
    assert_eq!(blocked(&known), Vec::<u64>::new());
    assert!(known.get(3).is_some_and(|one| one.ignored));
    assert!(known.knows(Some(2)) && !known.knows(Some(ME)));
}
