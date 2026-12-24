use std::collections::HashMap;

const ADMINISTRATOR: u64 = 1 << 3;
const KICK_MEMBERS: u64 = 1 << 1;
const BAN_MEMBERS: u64 = 1 << 2;
const MANAGE_CHANNELS: u64 = 1 << 4;
const MANAGE_SERVER: u64 = 1 << 5;
const MANAGE_MESSAGES: u64 = 1 << 13;
const MUTE_MEMBERS: u64 = 1 << 22;
const DEAFEN_MEMBERS: u64 = 1 << 23;
const MOVE_MEMBERS: u64 = 1 << 24;
const MANAGE_ROLES: u64 = 1 << 28;
const TIME_OUT_MEMBERS: u64 = 1 << 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Webhook,
    Owner,
    Admin,
    Staff,
    Mod,
    VoiceMod,
    ChatMod,
}

impl Tag {
    pub const ALL: [Self; 7] = [
        Self::Webhook,
        Self::Owner,
        Self::Admin,
        Self::Staff,
        Self::Mod,
        Self::VoiceMod,
        Self::ChatMod,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Webhook => "Webhook",
            Self::Owner => "Owner",
            Self::Admin => "Admin",
            Self::Staff => "Staff",
            Self::Mod => "Mod",
            Self::VoiceMod => "VC Mod",
            Self::ChatMod => "Chat Mod",
        }
    }

    const fn needs(self) -> u64 {
        match self {
            Self::Webhook | Self::Owner => 0,
            Self::Admin => ADMINISTRATOR,
            Self::Staff => MANAGE_SERVER | MANAGE_CHANNELS | MANAGE_ROLES,
            Self::Mod => MANAGE_MESSAGES | KICK_MEMBERS | BAN_MEMBERS,
            Self::VoiceMod => MOVE_MEMBERS | MUTE_MEMBERS | DEAFEN_MEMBERS,
            Self::ChatMod => TIME_OUT_MEMBERS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
    pub id: u64,
    pub member: bool,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Server {
    pub owner: Option<u64>,
    pub roles: HashMap<u64, u64>,
}

impl Server {
    #[must_use]
    pub fn permissions(
        &self,
        guild: u64,
        user: u64,
        roles: &[u64],
        overwrites: &[Overwrite],
    ) -> u64 {
        if self.owner == Some(user) {
            return u64::MAX;
        }
        let base = roles
            .iter()
            .chain([&guild])
            .filter_map(|role| self.roles.get(role))
            .fold(0, |all, permissions| all | permissions);
        if base & ADMINISTRATOR != 0 {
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
        let permissions = apply(base, &|found| !found.member && found.id == guild);
        let permissions = apply(permissions, &|found| {
            !found.member && found.id != guild && roles.contains(&found.id)
        });
        apply(permissions, &|found| found.member && found.id == user)
    }
}

#[must_use]
pub fn earned(permissions: u64, shows: impl Fn(Tag) -> bool) -> Option<Tag> {
    Tag::ALL
        .into_iter()
        .find(|&tag| tag.needs() & permissions != 0 && shows(tag))
}
