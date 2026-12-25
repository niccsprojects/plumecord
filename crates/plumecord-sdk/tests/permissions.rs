use plumecord_sdk::{ADMINISTRATOR, Overwrite, channel_permissions};

const GUILD: u64 = 10;
const ROLE: u64 = 20;
const USER: u64 = 30;
const VIEW: u64 = 1 << 10;

const fn overwrite(id: u64, member: bool, allow: u64, deny: u64) -> Overwrite {
    Overwrite {
        id,
        member,
        allow,
        deny,
    }
}

#[test]
fn a_role_beats_everyone_and_the_member_beats_the_role() {
    let everyone = overwrite(GUILD, false, 0, VIEW);
    let role = overwrite(ROLE, false, VIEW, 0);
    let member = overwrite(USER, true, 0, VIEW);
    let with = |list: &[Overwrite]| channel_permissions(VIEW, GUILD, USER, &[ROLE], list);
    assert_eq!(with(&[]), VIEW);
    assert_eq!(with(&[everyone]), 0);
    assert_eq!(with(&[role, everyone]), VIEW);
    assert_eq!(with(&[member, role, everyone]), 0);
    assert_eq!(
        channel_permissions(ADMINISTRATOR, GUILD, USER, &[], &[everyone]),
        u64::MAX
    );
}
