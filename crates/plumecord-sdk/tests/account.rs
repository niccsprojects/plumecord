use plumecord_sdk::{Account, AccountScope, NoFrontAccount};

#[test]
fn scope_never_returns_another_accounts_state() {
    let mut scope = AccountScope::<Vec<u32>>::new();
    scope
        .with_front(Account::Front(1), |_, s| s.push(7))
        .unwrap();
    let other = scope.with_front(Account::Front(2), |_, s| s.len()).unwrap();
    assert_eq!(other, 0);
    let back = scope
        .with_front(Account::Front(1), |_, s| s.clone())
        .unwrap();
    assert_eq!(back, vec![7]);
}

#[test]
fn no_front_account_refuses_writes() {
    let mut scope = AccountScope::<Vec<u32>>::new();
    let mut ran = false;
    let result = scope.with_front(Account::Unknown, |_, _| ran = true);
    assert_eq!(result, Err(NoFrontAccount));
    assert!(!ran);
}

#[test]
fn forget_drops_one_account() {
    let mut scope = AccountScope::<Vec<u32>>::new();
    scope
        .with_front(Account::Front(1), |_, s| s.push(1))
        .unwrap();
    scope
        .with_front(Account::Front(2), |_, s| s.push(2))
        .unwrap();
    scope.forget(1);
    assert_eq!(
        scope.with_front(Account::Front(1), |_, s| s.len()).unwrap(),
        0
    );
    assert_eq!(
        scope.with_front(Account::Front(2), |_, s| s.len()).unwrap(),
        1
    );
}

#[test]
fn account_from_option() {
    assert_eq!(Account::from(Some(5)), Account::Front(5));
    assert_eq!(Account::from(None), Account::Unknown);
}
