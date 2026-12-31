use crate::Hook;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{Action, MenuSide, MenuTarget, MessageAction, add_menu_action};

const SETTINGS: &str = "SELECT v FROM user_settings_proto WHERE k = 'settings.preloaded'";
const FOLDERS: u64 = 14;
const SERVERS: &str = "SELECT CAST(k AS INTEGER), \
    json_extract(CAST(v AS TEXT), '$.properties.name') FROM guilds";
const NAMED: usize = 3;
const MENU: &str = "folder-menu";
const NO_MENU: &str = "the menu on a folder was not found in this Discord version";

pub struct Folder {
    pub id: u64,
    pub name: Option<String>,
    pub servers: Vec<u64>,
}

impl Folder {
    pub fn title(&self, names: &[(u64, String)]) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let servers = self
            .servers
            .iter()
            .filter_map(|&server| name_of(names, server))
            .take(NAMED)
            .collect::<Vec<_>>();
        if servers.is_empty() {
            "Folder".to_owned()
        } else {
            servers.join(", ")
        }
    }
}

pub fn name_of(names: &[(u64, String)], server: u64) -> Option<&str> {
    names
        .iter()
        .find_map(|(id, name)| (*id == server).then_some(name.as_str()))
}

enum Part<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn varint(proto: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = proto.split_first()?;
        *proto = rest;
        value |= u64::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn parts(mut proto: &[u8]) -> impl Iterator<Item = (u64, Part<'_>)> {
    std::iter::from_fn(move || {
        let key = varint(&mut proto)?;
        let part = match key & 7 {
            0 => Part::Number(varint(&mut proto)?),
            1 => {
                let (number, rest) = proto.split_first_chunk()?;
                proto = rest;
                Part::Number(u64::from_le_bytes(*number))
            }
            2 => {
                let length = usize::try_from(varint(&mut proto)?).ok()?;
                let (bytes, rest) = proto.split_at_checked(length)?;
                proto = rest;
                Part::Bytes(bytes)
            }
            5 => {
                let (number, rest) = proto.split_first_chunk()?;
                proto = rest;
                Part::Number(u32::from_le_bytes(*number).into())
            }
            _ => return None,
        };
        Some((key >> 3, part))
    })
}

fn folder(proto: &[u8]) -> Option<Folder> {
    let (mut id, mut name, mut servers) = (None, None, Vec::new());
    for part in parts(proto) {
        match part {
            (1, Part::Number(server)) => servers.push(server),
            (1, Part::Bytes(packed)) => {
                servers.extend(packed.as_chunks().0.iter().copied().map(u64::from_le_bytes));
            }
            (2, Part::Bytes(value)) => {
                id = parts(value).find_map(|part| match part {
                    (1, Part::Number(id)) => Some(id),
                    _ => None,
                });
            }
            (3, Part::Bytes(value)) => {
                name = parts(value)
                    .find_map(|part| match part {
                        (1, Part::Bytes(name)) => String::from_utf8(name.to_vec()).ok(),
                        _ => None,
                    })
                    .filter(|name| !name.trim().is_empty());
            }
            _ => {}
        }
    }
    Some(Folder {
        id: id?,
        name,
        servers,
    })
}

fn folders_in(settings: &[u8]) -> Vec<Folder> {
    let list = parts(settings)
        .filter_map(|part| match part {
            (FOLDERS, Part::Bytes(list)) => Some(list),
            _ => None,
        })
        .last()
        .unwrap_or_default();
    parts(list)
        .filter_map(|part| match part {
            (1, Part::Bytes(entry)) => folder(entry),
            _ => None,
        })
        .collect()
}

pub fn menu_row(hook: Hook, row: &MessageAction) -> Result<Action, String> {
    let action = add_menu_action(hook.into(), MenuTarget::Guild, row);
    let action = action.map_err(|_| NO_MENU.to_owned())?;
    action
        .place(MenuSide::With, MENU)
        .map_err(|_| NO_MENU.to_owned())?;
    Ok(action)
}

pub async fn all() -> Result<Vec<Folder>, String> {
    let found = sql(SETTINGS.to_owned(), Vec::new()).await?;
    match found.rows.first().map(Vec::as_slice) {
        Some([Field::Blob(settings)]) => Ok(folders_in(settings)),
        Some(_) => Err("Discord's settings are kept in another way".to_owned()),
        None => Err("Discord has not kept its settings yet".to_owned()),
    }
}

pub async fn names() -> Result<Vec<(u64, String)>, String> {
    let found = sql(SERVERS.to_owned(), Vec::new()).await?;
    Ok(found
        .rows
        .iter()
        .filter_map(|row| match row.as_slice() {
            [Field::Integer(id), Field::Text(name)] if !name.is_empty() => {
                Some((u64::try_from(*id).ok()?, name.clone()))
            }
            _ => None,
        })
        .collect())
}
