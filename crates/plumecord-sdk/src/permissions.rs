pub const ADMINISTRATOR: u64 = 1 << 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
    pub id: u64,
    pub member: bool,
    pub allow: u64,
    pub deny: u64,
}

#[must_use]
pub fn channel_permissions(
    server: u64,
    guild: u64,
    user: u64,
    roles: &[u64],
    overwrites: &[Overwrite],
) -> u64 {
    if server & ADMINISTRATOR != 0 {
        return u64::MAX;
    }
    let apply = |permissions: u64, applies: &dyn Fn(&Overwrite) -> bool| {
        let (allow, deny) = overwrites
            .iter()
            .filter(|overwrite| applies(overwrite))
            .fold((0, 0), |(allow, deny), overwrite| {
                (allow | overwrite.allow, deny | overwrite.deny)
            });
        permissions & !deny | allow
    };
    let everyone = apply(server, &|found| !found.member && found.id == guild);
    let with_roles = apply(everyone, &|found| {
        !found.member && found.id != guild && roles.contains(&found.id)
    });
    apply(with_roles, &|found| found.member && found.id == user)
}
