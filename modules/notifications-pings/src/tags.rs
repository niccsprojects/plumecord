#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    Person,
    ServerGone,
    ServerHere,
    GroupGone,
    GroupHere,
    Own,
    OwnRoles,
    Roles,
    Devices,
    DeviceDialog,
    DeviceName,
    DeviceReset,
    DeviceSave,
    DeviceCancel,
    Incoming,
    Silence,
    Hear,
    ReplyPings,
    Read,
    Names,
    Window,
    Mine,
    Found,
    Page,
    OpenMatches,
    Matches,
    ClearMatches,
    OpenEditor,
    Editor,
    AddKeyword,
    Back,
    PlaceSearch,
    Place(u32),
    Jump(u32),
    Forget(u32),
    Keyword(u32, Part),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Open,
    Text,
    Delete,
    Case,
    Whole,
    Bots,
    Both,
    AddOnly,
    AddNot,
    Only(u32),
    Not(u32),
}

const FIXED: [Hook; 32] = [
    Hook::Person,
    Hook::ServerGone,
    Hook::ServerHere,
    Hook::GroupGone,
    Hook::GroupHere,
    Hook::Own,
    Hook::OwnRoles,
    Hook::Roles,
    Hook::Devices,
    Hook::DeviceDialog,
    Hook::DeviceName,
    Hook::DeviceReset,
    Hook::DeviceSave,
    Hook::DeviceCancel,
    Hook::Incoming,
    Hook::Silence,
    Hook::Hear,
    Hook::ReplyPings,
    Hook::Read,
    Hook::Names,
    Hook::Window,
    Hook::Mine,
    Hook::Found,
    Hook::Page,
    Hook::OpenMatches,
    Hook::Matches,
    Hook::ClearMatches,
    Hook::OpenEditor,
    Hook::Editor,
    Hook::AddKeyword,
    Hook::Back,
    Hook::PlaceSearch,
];
const PARTS: [Part; 9] = [
    Part::Open,
    Part::Text,
    Part::Delete,
    Part::Case,
    Part::Whole,
    Part::Bots,
    Part::Both,
    Part::AddOnly,
    Part::AddNot,
];
const ONLY_TAGS: u32 = 16;
const NOT_TAGS: u32 = 128;
const PART_TAGS: u32 = 256;
const JUMP_TAGS: u32 = 1 << 16;
const FORGET_TAGS: u32 = 2 << 16;
const KEYWORD_TAGS: u32 = 3 << 16;
const PLACE_TAGS: u32 = 4 << 16;

fn tag_of<T: PartialEq>(known: &[T], one: &T) -> u32 {
    (0..)
        .zip(known)
        .find_map(|(tag, known)| (known == one).then_some(tag))
        .unwrap_or(u32::MAX)
}

impl From<Hook> for u32 {
    fn from(hook: Hook) -> Self {
        match hook {
            Hook::Place(index) => PLACE_TAGS + index,
            Hook::Jump(index) => JUMP_TAGS + index,
            Hook::Forget(index) => FORGET_TAGS + index,
            Hook::Keyword(index, part) => {
                let part = match part {
                    Part::Only(at) => ONLY_TAGS + at,
                    Part::Not(at) => NOT_TAGS + at,
                    fixed => tag_of(&PARTS, &fixed),
                };
                KEYWORD_TAGS + index * PART_TAGS + part
            }
            fixed => tag_of(&FIXED, &fixed),
        }
    }
}

impl TryFrom<u32> for Hook {
    type Error = u32;

    fn try_from(tag: u32) -> Result<Self, u32> {
        let at = |index: u32| usize::try_from(index).map_err(|_| tag);
        if let Some(index) = tag.checked_sub(PLACE_TAGS) {
            return Ok(Self::Place(index));
        }
        if let Some(keyword) = tag.checked_sub(KEYWORD_TAGS) {
            let part = keyword % PART_TAGS;
            let part = if let Some(at) = part.checked_sub(NOT_TAGS) {
                Part::Not(at)
            } else if let Some(at) = part.checked_sub(ONLY_TAGS) {
                Part::Only(at)
            } else {
                *PARTS.get(at(part)?).ok_or(tag)?
            };
            return Ok(Self::Keyword(keyword / PART_TAGS, part));
        }
        if let Some(index) = tag.checked_sub(FORGET_TAGS) {
            return Ok(Self::Forget(index));
        }
        if let Some(index) = tag.checked_sub(JUMP_TAGS) {
            return Ok(Self::Jump(index));
        }
        FIXED.get(at(tag)?).copied().ok_or(tag)
    }
}
