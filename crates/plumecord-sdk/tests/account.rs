use plumecord_sdk::AccountScope;

#[test]
fn scope_never_returns_another_accounts_state() {
    let mut scope = AccountScope::<Vec<u32>>::new();
    scope.with_front(Some(1), |_, s| s.push(7)).unwrap();
    assert_eq!(scope.with_front(Some(2), |_, s| s.len()), Some(0));
    assert_eq!(scope.with_front(Some(1), |_, s| s.clone()), Some(vec![7]));
}

#[test]
fn no_front_account_refuses_writes() {
    let mut scope = AccountScope::<Vec<u32>>::new();
    let mut ran = false;
    assert_eq!(scope.with_front(None, |_, _| ran = true), None);
    assert!(!ran);
}
