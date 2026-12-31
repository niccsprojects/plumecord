use plumecord_sdk::Overwrite;

pub const ADMINISTRATOR: u32 = 3;
pub const VIEW_CHANNEL: u32 = 10;
pub const READ_HISTORY: u32 = 16;
const SEND_MESSAGES: u32 = 11;
const CONNECT: u32 = 20;
const MANAGE_THREADS: u32 = 34;
const SEND_IN_THREADS: u32 = 38;
const CHANNEL_STATUS: u32 = 48;
const WRITTEN: [u32; 6] = [12, 14, 15, 17, 46, 49];
const TALKING: [u32; 11] = [4, 8, 9, 21, 22, 23, 24, 25, 32, 42, 45];
const IN_CHANNEL: [(u32, &str, &str); 2] = [
    (4, "Manage channel", "Change or delete this channel"),
    (
        28,
        "Manage permissions",
        "Change the permissions of this channel",
    ),
];
const NAMED: usize = 3;
pub const EVERYONE: &str = "@everyone";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Thread,
    PrivateThread,
    Voice,
    Stage,
}

impl Kind {
    pub const fn of(channel: i64) -> Option<Self> {
        match channel {
            2 => Some(Self::Voice),
            4 => None,
            10 | 11 => Some(Self::Thread),
            12 => Some(Self::PrivateThread),
            13 => Some(Self::Stage),
            _ => Some(Self::Text),
        }
    }

    pub const fn thread(self) -> bool {
        matches!(self, Self::Thread | Self::PrivateThread)
    }

    const fn talk(self) -> bool {
        matches!(self, Self::Voice | Self::Stage)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fits {
    Server,
    Every,
    Channel,
    Threads,
    Starts,
    Quiet,
    Speech,
    Talk,
    Stage,
}

impl Fits {
    fn channel(self, kind: Option<Kind>) -> bool {
        let Some(kind) = kind else {
            return self != Self::Server;
        };
        match self {
            Self::Server => false,
            Self::Every => true,
            Self::Channel => !kind.thread(),
            Self::Threads => !kind.talk(),
            Self::Starts => kind == Kind::Text,
            Self::Quiet => kind != Kind::Stage,
            Self::Speech => kind == Kind::Voice,
            Self::Talk => kind.talk(),
            Self::Stage => kind == Kind::Stage,
        }
    }
}

pub struct Right {
    pub bit: u32,
    pub name: &'static str,
    pub text: &'static str,
    pub about: &'static str,
    fits: Fits,
}

const fn right(
    bit: u32,
    name: &'static str,
    text: &'static str,
    about: &'static str,
    fits: Fits,
) -> Right {
    Right {
        bit,
        name,
        text,
        about,
        fits,
    }
}

pub struct Group {
    pub name: &'static str,
    pub rights: &'static [Right],
}

pub const GROUPS: [Group; 8] = [
    Group {
        name: "Everything",
        rights: &[right(
            ADMINISTRATOR,
            "Administrator",
            "ROLE_PERMISSIONS_ADMINISTRATOR_DESCRIPTION",
            "Every permission, and no channel can take one away",
            Fits::Server,
        )],
    },
    Group {
        name: "Server",
        rights: &[
            right(
                VIEW_CHANNEL,
                "View channels",
                "ROLE_PERMISSIONS_VIEW_CHANNEL_DESCRIPTION",
                "See channels, except private ones",
                Fits::Every,
            ),
            right(
                4,
                "Manage channels",
                "ROLE_PERMISSIONS_MANAGE_CHANNELS_DESCRIPTION",
                "Make, change and delete channels",
                Fits::Channel,
            ),
            right(
                28,
                "Manage roles",
                "ROLE_PERMISSIONS_MANAGE_ROLES_DESCRIPTION",
                "Make, change and delete roles below their own highest role",
                Fits::Channel,
            ),
            right(
                43,
                "Create expressions",
                "ROLE_PERMISSIONS_CREATE_EXPRESSIONS_DESCRIPTION",
                "Add emoji, stickers and sounds",
                Fits::Server,
            ),
            right(
                30,
                "Manage expressions",
                "ROLE_PERMISSIONS_MANAGE_EXPRESSIONS_DESCRIPTION",
                "Change and delete emoji, stickers and sounds",
                Fits::Server,
            ),
            right(
                7,
                "View audit log",
                "ROLE_PERMISSIONS_VIEW_AUDIT_LOG_DESCRIPTION",
                "See who changed what in this server",
                Fits::Server,
            ),
            right(
                19,
                "View server insights",
                "ROLE_PERMISSIONS_VIEW_GUILD_ANALYTICS_DESCRIPTION",
                "See how the server grows and how active it is",
                Fits::Server,
            ),
            right(
                41,
                "View server subscription insights",
                "ROLE_PERMISSIONS_VIEW_CREATOR_MONETIZATION_ANALYTICS_DESCRIPTION",
                "See the income and members from server subscriptions",
                Fits::Server,
            ),
            right(
                29,
                "Manage webhooks",
                "ROLE_PERMISSIONS_MANAGE_WEBHOOKS_DESCRIPTION",
                "Make, change and delete webhooks, which post messages from other apps",
                Fits::Channel,
            ),
            right(
                5,
                "Manage server",
                "ROLE_PERMISSIONS_MANAGE_SERVER_DESCRIPTION",
                "Change the server's name and settings, see all invites, add apps, set up AutoMod",
                Fits::Server,
            ),
        ],
    },
    Group {
        name: "Members",
        rights: &[
            right(
                0,
                "Create invite",
                "ROLE_PERMISSIONS_CREATE_INSTANT_INVITE_DESCRIPTION",
                "Invite new people",
                Fits::Channel,
            ),
            right(
                26,
                "Change nickname",
                "ROLE_PERMISSIONS_CHANGE_NICKNAME_DESCRIPTION",
                "Change their own nickname here",
                Fits::Server,
            ),
            right(
                27,
                "Manage nicknames",
                "ROLE_PERMISSIONS_MANAGE_NICKNAMES_DESCRIPTION",
                "Change other people's nicknames",
                Fits::Server,
            ),
            right(
                1,
                "Kick, approve and reject members",
                "ROLE_PERMISSIONS_KICK_MEMBERS_AND_REVIEW_APPLICATION_DESCRIPTION",
                "Remove people, who can come back with an invite, and decide on people who ask to join",
                Fits::Server,
            ),
            right(
                2,
                "Ban members",
                "ROLE_PERMISSIONS_BAN_MEMBERS_DESCRIPTION",
                "Remove people for good and delete their messages",
                Fits::Server,
            ),
            right(
                40,
                "Timeout members",
                "ROLE_PERMISSIONS_MODERATE_MEMBER_DESCRIPTION",
                "Stop people from writing, reacting and speaking for a while",
                Fits::Server,
            ),
        ],
    },
    Group {
        name: "Messages",
        rights: &[
            right(
                SEND_MESSAGES,
                "Send messages",
                "ROLE_PERMISSIONS_SEND_MESSAGES_WITH_FORUMS_DESCRIPTION",
                "Write messages, and posts in forums",
                Fits::Channel,
            ),
            right(
                SEND_IN_THREADS,
                "Send messages in threads",
                "ROLE_PERMISSIONS_SEND_MESSAGES_IN_THREADS_AND_FORUM_POSTS_DESCRIPTION",
                "Write in threads and forum posts",
                Fits::Threads,
            ),
            right(
                35,
                "Create public threads",
                "ROLE_PERMISSIONS_CREATE_PUBLIC_THREADS_DESCRIPTION",
                "Start threads everyone in the channel can see",
                Fits::Starts,
            ),
            right(
                36,
                "Create private threads",
                "ROLE_PERMISSIONS_CREATE_PRIVATE_THREADS_DESCRIPTION",
                "Start threads only invited people can see",
                Fits::Starts,
            ),
            right(
                14,
                "Embed links",
                "ROLE_PERMISSIONS_EMBED_LINKS_DESCRIPTION",
                "Links they send show a preview",
                Fits::Every,
            ),
            right(
                15,
                "Attach files",
                "ROLE_PERMISSIONS_ATTACH_FILES_DESCRIPTION",
                "Send pictures and files",
                Fits::Every,
            ),
            right(
                6,
                "Add reactions",
                "ROLE_PERMISSIONS_ADD_REACTIONS_DESCRIPTION",
                "Add a new reaction. Without it they can still use the ones already there",
                Fits::Every,
            ),
            right(
                18,
                "Use external emoji",
                "ROLE_PERMISSIONS_USE_EXTERNAL_EMOJIS_DESCRIPTION",
                "Use emoji from other servers, with Nitro",
                Fits::Every,
            ),
            right(
                37,
                "Use external stickers",
                "ROLE_PERMISSIONS_USE_EXTERNAL_STICKERS_DESCRIPTION",
                "Use stickers from other servers, with Nitro",
                Fits::Every,
            ),
            right(
                17,
                "Mention @everyone, @here and all roles",
                "ROLE_PERMISSIONS_MENTION_EVERYONE_DESCRIPTION",
                "Ping everyone at once, and every role",
                Fits::Every,
            ),
            right(
                13,
                "Manage messages",
                "ROLE_PERMISSIONS_MANAGE_MESSAGES_DESCRIPTION",
                "Delete other people's messages and remove their previews",
                Fits::Every,
            ),
            right(
                51,
                "Pin messages",
                "ROLE_PERMISSIONS_PIN_MESSAGES_DESCRIPTION",
                "Pin and unpin any message",
                Fits::Threads,
            ),
            right(
                52,
                "Bypass slowmode",
                "ROLE_PERMISSIONS_BYPASS_SLOWMODE_DESCRIPTION",
                "Write without waiting while slowmode is on",
                Fits::Every,
            ),
            right(
                MANAGE_THREADS,
                "Manage threads",
                "ROLE_PERMISSIONS_MANAGE_THREADS_AND_FORUMS_DESCRIPTION",
                "Rename, close and delete threads, and see private ones",
                Fits::Threads,
            ),
            right(
                READ_HISTORY,
                "Read message history",
                "ROLE_PERMISSIONS_READ_MESSAGE_HISTORY_DESCRIPTION",
                "Read messages from before they came online",
                Fits::Every,
            ),
            right(
                12,
                "Send text-to-speech messages",
                "ROLE_PERMISSIONS_SEND_TTS_MESSAGES_DESCRIPTION",
                "Have a message read out loud with /tts",
                Fits::Every,
            ),
            right(
                46,
                "Send voice messages",
                "ROLE_PERMISSIONS_SEND_VOICE_MESSAGE_GUILD_DESCRIPTION",
                "Send recorded voice messages",
                Fits::Every,
            ),
            right(
                49,
                "Create polls",
                "ROLE_PERMISSIONS_SEND_POLLS_DESCRIPTION_GUILD",
                "Start polls",
                Fits::Every,
            ),
        ],
    },
    Group {
        name: "Voice",
        rights: &[
            right(
                CONNECT,
                "Connect",
                "ROLE_PERMISSIONS_CONNECT_DESCRIPTION",
                "Join voice channels",
                Fits::Talk,
            ),
            right(
                21,
                "Speak",
                "ROLE_PERMISSIONS_SPEAK_DESCRIPTION",
                "Talk in voice channels",
                Fits::Speech,
            ),
            right(
                9,
                "Video",
                "ROLE_PERMISSIONS_STREAM_DESCRIPTION",
                "Share their camera, screen or a game",
                Fits::Talk,
            ),
            right(
                42,
                "Use soundboard",
                "ROLE_PERMISSIONS_USE_SOUNDBOARD_DESCRIPTION",
                "Play sounds from the soundboard",
                Fits::Speech,
            ),
            right(
                45,
                "Use external sounds",
                "ROLE_PERMISSIONS_USE_EXTERNAL_SOUNDS_DESCRIPTION",
                "Play sounds from other servers, with Nitro",
                Fits::Speech,
            ),
            right(
                25,
                "Use voice activity",
                "ROLE_PERMISSIONS_USE_VAD_DESCRIPTION",
                "Talk without push to talk",
                Fits::Speech,
            ),
            right(
                8,
                "Priority speaker",
                "ROLE_PERMISSIONS_PRIORITY_SPEAKER_DESCRIPTION",
                "Others get quieter while they talk",
                Fits::Speech,
            ),
            right(
                22,
                "Mute members",
                "ROLE_PERMISSIONS_MUTE_MEMBERS_DESCRIPTION",
                "Mute other people for everyone",
                Fits::Talk,
            ),
            right(
                23,
                "Deafen members",
                "ROLE_PERMISSIONS_DEAFEN_MEMBERS_DESCRIPTION",
                "Deafen other people for everyone",
                Fits::Speech,
            ),
            right(
                24,
                "Move members",
                "ROLE_PERMISSIONS_MOVE_MEMBERS_DESCRIPTION",
                "Move people between voice channels and disconnect them",
                Fits::Talk,
            ),
            right(
                CHANNEL_STATUS,
                "Set voice channel status",
                "VOICE_CHANNEL_STATUS_PERMISSION_DESCRIPTION",
                "Write the status of a voice channel",
                Fits::Speech,
            ),
        ],
    },
    Group {
        name: "Stage",
        rights: &[right(
            32,
            "Request to speak",
            "ROLE_PERMISSIONS_REQUEST_TO_SPEAK_DESCRIPTION",
            "Ask to speak in a stage channel",
            Fits::Stage,
        )],
    },
    Group {
        name: "Apps",
        rights: &[
            right(
                31,
                "Use application commands",
                "ROLE_PERMISSIONS_USE_APPLICATION_COMMANDS_GUILD_DESCRIPTION",
                "Use slash commands and app commands in menus",
                Fits::Every,
            ),
            right(
                39,
                "Use activities",
                "ROLE_PERMISSIONS_USE_EMBEDDED_ACTIVITIES_DESCRIPTION",
                "Start activities",
                Fits::Quiet,
            ),
            right(
                50,
                "Use external apps",
                "ROLE_PERMISSIONS_USE_EXTERNAL_APPS_GUILD_DESCRIPTION",
                "Use their own apps here. Without it only they see the answers",
                Fits::Every,
            ),
        ],
    },
    Group {
        name: "Events",
        rights: &[
            right(
                44,
                "Create events",
                "ROLE_PERMISSIONS_CREATE_EVENTS_DESCRIPTION",
                "Make events",
                Fits::Talk,
            ),
            right(
                33,
                "Manage events",
                "ROLE_PERMISSIONS_MANAGE_EVENTS_DESCRIPTION",
                "Change and cancel events",
                Fits::Talk,
            ),
        ],
    },
];

pub struct Role {
    pub id: u64,
    pub name: String,
    pub permissions: u64,
    pub color: Option<u32>,
    pub icon: Option<String>,
}

impl Role {
    const fn gives(&self, bit: u32) -> bool {
        self.permissions & (1 << bit) != 0
    }
}

pub struct Rules {
    pub kind: Option<Kind>,
    pub overwrites: Vec<Overwrite>,
}

pub struct Person {
    pub id: u64,
    pub roles: Vec<u64>,
    pub owner: bool,
    pub timed_out: bool,
}

pub struct Line {
    pub right: &'static Right,
    pub on: bool,
    pub why: Option<String>,
    here: bool,
}

impl Line {
    pub fn in_channel(&self) -> Option<(&'static str, &'static str)> {
        IN_CHANNEL
            .iter()
            .find(|(bit, ..)| self.here && *bit == self.right.bit)
            .map(|&(_, name, about)| (name, about))
    }
}

pub struct Section {
    pub name: &'static str,
    pub lines: Vec<Line>,
}

#[derive(Default)]
pub struct Sheet {
    pub note: Option<String>,
    pub sections: Vec<Section>,
}

fn sections(line: impl Fn(&'static Right) -> Option<Line>) -> Vec<Section> {
    GROUPS
        .iter()
        .map(|group| Section {
            name: group.name,
            lines: group.rights.iter().filter_map(&line).collect(),
        })
        .filter(|section| !section.lines.is_empty())
        .collect()
}

pub fn of_role(role: &Role) -> Sheet {
    let everything = role.gives(ADMINISTRATOR);
    Sheet {
        note: everything.then(|| "Administrators may do everything, in every channel".to_owned()),
        sections: sections(|right| {
            Some(Line {
                right,
                on: everything || role.gives(right.bit),
                why: None,
                here: false,
            })
        }),
    }
}

pub fn of_overwrite(rule: &Overwrite, kind: Option<Kind>) -> Sheet {
    let found = sections(|right| {
        let bit = 1u64 << right.bit;
        let on = rule.allow & bit != 0;
        (right.fits.channel(kind) && (on || rule.deny & bit != 0)).then_some(Line {
            right,
            on,
            why: None,
            here: true,
        })
    });
    let note = if found.is_empty() {
        "This channel changes nothing here"
    } else {
        "Only what this channel changes"
    };
    Sheet {
        note: Some(note.to_owned()),
        sections: found,
    }
}

fn listed(names: &[&str]) -> String {
    let shown = names.len().min(NAMED);
    let first = names[..shown].join(", ");
    match names.len() - shown {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

fn from_roles(bit: u32, held: &[&Role], guild: u64) -> Option<String> {
    let givers = held
        .iter()
        .filter(|role| role.gives(bit))
        .collect::<Vec<_>>();
    if givers.iter().any(|role| role.id == guild) {
        return Some(format!("From {EVERYONE}"));
    }
    let names = givers
        .iter()
        .map(|role| role.name.as_str())
        .collect::<Vec<_>>();
    (!names.is_empty()).then(|| format!("From {}", listed(&names)))
}

fn in_channel(
    bit: u32,
    person: &Person,
    held: &[&Role],
    rules: &[Overwrite],
    guild: u64,
) -> Option<(bool, String)> {
    let mask = 1u64 << bit;
    let own = rules
        .iter()
        .find(|rule| rule.member && rule.id == person.id);
    if let Some(rule) = own {
        if rule.allow & mask != 0 {
            return Some((true, "This channel allows it for them".to_owned()));
        }
        if rule.deny & mask != 0 {
            return Some((false, "This channel denies it for them".to_owned()));
        }
    }
    let named = |picks: &dyn Fn(&Overwrite) -> bool| {
        held.iter()
            .filter(|role| role.id != guild)
            .filter(|role| {
                rules
                    .iter()
                    .any(|rule| !rule.member && rule.id == role.id && picks(rule))
            })
            .map(|role| role.name.as_str())
            .collect::<Vec<_>>()
    };
    let allowed = named(&|rule| rule.allow & mask != 0);
    if !allowed.is_empty() {
        let text = format!("This channel allows it for {}", listed(&allowed));
        return Some((true, text));
    }
    let denied = named(&|rule| rule.deny & mask != 0);
    if !denied.is_empty() {
        let text = format!("This channel denies it for {}", listed(&denied));
        return Some((false, text));
    }
    let everyone = rules.iter().find(|rule| !rule.member && rule.id == guild)?;
    if everyone.allow & mask != 0 {
        let text = format!("This channel allows it for {EVERYONE}");
        return Some((true, text));
    }
    (everyone.deny & mask != 0).then(|| (false, format!("This channel denies it for {EVERYONE}")))
}

pub fn held<'a>(person: &Person, roles: &'a [Role], guild: u64) -> Vec<&'a Role> {
    roles
        .iter()
        .filter(|role| role.id == guild || person.roles.contains(&role.id))
        .collect()
}

struct Limits {
    timed_out: bool,
    locked: bool,
    silent: Option<&'static str>,
    invited: bool,
}

impl Limits {
    fn of(timed_out: bool, kind: Option<Kind>, may: impl Fn(u32) -> bool) -> Self {
        let (write, silent) = if kind.is_some_and(Kind::thread) {
            (SEND_IN_THREADS, "Not without Send messages in threads")
        } else {
            (SEND_MESSAGES, "Not without Send messages")
        };
        Self {
            timed_out,
            locked: kind.is_some_and(Kind::talk) && !may(CONNECT),
            silent: (kind.is_some() && !may(write)).then_some(silent),
            invited: kind == Some(Kind::PrivateThread) && (timed_out || !may(MANAGE_THREADS)),
        }
    }

    fn takes(&self, bit: u32) -> Option<&'static str> {
        if self.timed_out && !matches!(bit, VIEW_CHANNEL | READ_HISTORY) {
            Some("Not while they are timed out")
        } else if self.locked && TALKING.contains(&bit) {
            Some("Not without Connect")
        } else {
            self.silent.filter(|_| WRITTEN.contains(&bit))
        }
    }

    fn knows(&self, bit: u32) -> bool {
        !self.locked
            || matches!(bit, VIEW_CHANNEL | CONNECT | CHANNEL_STATUS)
            || TALKING.contains(&bit)
    }

    fn note(&self) -> Option<String> {
        let notes = [
            (
                self.timed_out,
                "Timed out, so only reading works until it ends",
            ),
            (self.invited, "Only if they are in this private thread"),
            (
                self.locked,
                "Can't connect, which turns off other permissions here",
            ),
        ]
        .into_iter()
        .filter_map(|(applies, note)| applies.then_some(note))
        .collect::<Vec<_>>();
        (!notes.is_empty()).then(|| notes.join(". "))
    }
}

pub fn of_person(person: &Person, roles: &[Role], place: Option<&Rules>, guild: u64) -> Sheet {
    let held = held(person, roles, guild);
    let shown = |right: &Right| place.is_none_or(|place| right.fits.channel(place.kind));
    let everything = if person.owner {
        Some("Owns the server and may do everything".to_owned())
    } else {
        from_roles(ADMINISTRATOR, &held, guild)
            .map(|from| format!("May do everything as administrator. {from}"))
    };
    if everything.is_some() {
        return Sheet {
            note: everything,
            sections: sections(|right| {
                shown(right).then_some(Line {
                    right,
                    on: true,
                    why: None,
                    here: place.is_some(),
                })
            }),
        };
    }
    let decided = |bit: u32| {
        place
            .and_then(|place| in_channel(bit, person, &held, &place.overwrites, guild))
            .map_or_else(
                || {
                    let from = from_roles(bit, &held, guild);
                    (from.is_some(), from)
                },
                |(on, why)| (on, Some(why)),
            )
    };
    if place.is_some() {
        let (sees, why) = decided(VIEW_CHANNEL);
        if !sees {
            let why = why.map_or_else(String::new, |why| format!(". {why}"));
            return Sheet {
                note: Some(format!("Can't see this channel{why}")),
                sections: Vec::new(),
            };
        }
    }
    let kind = place.and_then(|place| place.kind);
    let limits = Limits::of(person.timed_out, kind, |bit| decided(bit).0);
    Sheet {
        note: limits.note(),
        sections: sections(|right| {
            if !shown(right) || !limits.knows(right.bit) {
                return None;
            }
            let (given, why) = decided(right.bit);
            let taken = limits.takes(right.bit).filter(|_| given);
            let on = given && taken.is_none();
            let why = taken
                .or_else(|| {
                    (on && limits.locked && right.bit == CHANNEL_STATUS)
                        .then_some("Only while they are already connected")
                })
                .map(str::to_owned)
                .or(why)
                .or_else(|| (!on).then(|| "No role gives it".to_owned()));
            Some(Line {
                right,
                on,
                why,
                here: place.is_some(),
            })
        }),
    }
}
