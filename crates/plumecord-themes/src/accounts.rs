use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value};

use crate::store::{
    Dirs, Id, Installed, LOOK as LIVE, Safe, StoreError, Worn, held, hold_as, is_gone, make_safe,
    raw_state, read_look, save_state, set_aside, sound_look, wear,
};

pub const EACH: &str = "each_account";
const KEPT: &str = "accounts";
const FRONT: &str = "account";
const COMING: &str = "coming_account";
const UNREAD: &str = "account_unread";
const FILE: &str = "account-";
const OLDER: &str = "-older";
const LIVE_OLDER: &str = "look-older";
const THEME: &str = "theme";
const LOOK: &str = "look";
const SONG: &str = "song";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Followed {
    Same,
    Changed,
    Unread,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Older {
    Nothing,
    Theme,
    Aside,
}

impl From<Safe> for Older {
    fn from(safe: Safe) -> Self {
        match safe {
            Safe::Nothing => Self::Nothing,
            Safe::Theme(_) => Self::Theme,
            Safe::Aside => Self::Aside,
        }
    }
}

static MADE_SAFE: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

fn made_safe() -> MutexGuard<'static, BTreeMap<PathBuf, String>> {
    MADE_SAFE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn forget_safe(dirs: &Dirs) {
    let store = dirs.store();
    made_safe().retain(|path, _| !path.starts_with(&store));
}

fn safe_once(
    theme: Option<&str>,
    from: &Path,
    stem: &str,
    dirs: &Dirs,
) -> Result<Safe, StoreError> {
    let work = read_look(from).ok();
    if work.is_some() && made_safe().get(from) == work.as_ref() {
        return Ok(Safe::Nothing);
    }
    let safe = make_safe(theme, from, stem, dirs)?;
    if let (Safe::Theme(_), Some(work)) = (&safe, work) {
        made_safe().insert(from.to_owned(), work);
    }
    Ok(safe)
}

#[derive(Default)]
struct Own {
    worn: Worn,
    song: bool,
}

fn now(raw: &Map<String, Value>, dirs: &Dirs) -> Result<Own, StoreError> {
    Ok(Own {
        worn: Worn {
            theme: text(raw, THEME),
            look: sound_look(dirs)?,
        },
        song: is_on(raw, SONG),
    })
}

fn is_on(raw: &Map<String, Value>, key: &str) -> bool {
    raw.get(key).and_then(Value::as_bool) == Some(true)
}

fn text(raw: &Map<String, Value>, key: &str) -> Option<String> {
    raw.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn file(user: &str, dirs: &Dirs) -> PathBuf {
    held(&format!("{FILE}{user}"), dirs)
}

fn older(user: &str) -> String {
    format!("{FILE}{user}{OLDER}")
}

fn entry<'a>(user: &str, raw: &'a Map<String, Value>) -> Option<&'a Map<String, Value>> {
    raw.get(KEPT)?.get(user)?.as_object()
}

fn secure(user: &str, raw: &Map<String, Value>, dirs: &Dirs) -> Result<Safe, StoreError> {
    let theme = entry(user, raw).and_then(|entry| text(entry, THEME));
    safe_once(theme.as_deref(), &file(user, dirs), &older(user), dirs)
}

fn keep(
    user: &str,
    own: &Own,
    raw: &mut Map<String, Value>,
    dirs: &Dirs,
) -> Result<(), StoreError> {
    let written = own.worn.look.is_some() && own.worn.look == read_look(&file(user, dirs)).ok();
    if !written && (is_on(raw, UNREAD) || entry(user, raw).is_none()) {
        match secure(user, raw, dirs) {
            Err(StoreError::Unreadable) => set_aside(&file(user, dirs), &older(user), dirs)?,
            safe => drop(safe?),
        }
    }
    hold_as(&format!("{FILE}{user}"), own.worn.look.as_deref(), dirs)?;
    let mut entry = Map::new();
    if let Some(theme) = &own.worn.theme {
        entry.insert(THEME.to_owned(), Value::String(theme.clone()));
    }
    entry.insert(LOOK.to_owned(), Value::Bool(own.worn.look.is_some()));
    entry.insert(SONG.to_owned(), Value::Bool(own.song));
    let mut kept = match raw.remove(KEPT) {
        Some(Value::Object(kept)) => kept,
        _ => Map::new(),
    };
    kept.insert(user.to_owned(), Value::Object(entry));
    raw.insert(KEPT.to_owned(), Value::Object(kept));
    Ok(())
}

fn kept(user: &str, raw: &Map<String, Value>, dirs: &Dirs) -> Option<Result<Own, StoreError>> {
    let entry = entry(user, raw)?;
    let theme = text(entry, THEME);
    let song = is_on(entry, SONG);
    if let Some(Id::Mine(slug)) = theme.as_deref().and_then(Id::parse)
        && is_gone(&dirs.mine(&slug))
    {
        return Some(
            set_aside(&file(user, dirs), &older(user), dirs).map(|()| Own {
                song,
                ..Own::default()
            }),
        );
    }
    let look = is_on(entry, LOOK).then(|| read_look(&file(user, dirs)));
    Some(look.transpose().map(|look| Own {
        worn: Worn { theme, look },
        song,
    }))
}

fn keep_between(raw: &Map<String, Value>, dirs: &Dirs) -> Result<(), StoreError> {
    let live = now(raw, dirs)?.worn;
    let Some(look) = live.look else {
        return Ok(());
    };
    let of_an_account = raw
        .get(KEPT)
        .and_then(Value::as_object)
        .is_some_and(|kept| {
            kept.keys()
                .any(|user| read_look(&file(user, dirs)).is_ok_and(|held| held == look))
        });
    if !of_an_account {
        let path = dirs.store().join(LIVE);
        safe_once(live.theme.as_deref(), &path, LIVE_OLDER, dirs)?;
    }
    Ok(())
}

fn leave(raw: &mut Map<String, Value>, dirs: &Dirs) -> Result<(), StoreError> {
    if raw.contains_key(COMING) {
        return keep_between(raw, dirs);
    }
    let Some(front) = text(raw, FRONT) else {
        return Ok(());
    };
    let own = now(raw, dirs)?;
    if is_on(raw, UNREAD) && own.worn == Worn::default() {
        return Ok(());
    }
    keep(&front, &own, raw, dirs)
}

fn arrived(user: &str, song: Option<bool>, unread: bool, dirs: &Dirs) -> Result<(), StoreError> {
    let mut raw = raw_state(dirs)?;
    raw.insert(FRONT.to_owned(), Value::String(user.to_owned()));
    raw.remove(COMING);
    raw.remove(UNREAD);
    if unread {
        raw.insert(UNREAD.to_owned(), Value::Bool(true));
    }
    if let Some(song) = song {
        raw.insert(SONG.to_owned(), Value::Bool(song));
    }
    save_state(&raw, dirs)?;
    forget_safe(dirs);
    Ok(())
}

fn save_older(user: &str, raw: &Map<String, Value>, dirs: &Dirs) -> Result<Older, StoreError> {
    let on = now(raw, dirs)?.worn;
    let theme = entry(user, raw).and_then(|entry| text(entry, THEME));
    if on.theme == theme && on.look.is_some() && on.look == read_look(&file(user, dirs)).ok() {
        return Ok(Older::Nothing);
    }
    secure(user, raw, dirs).map(Older::from)
}

pub fn follow(user: u64, dirs: &Dirs, installed: Installed) -> Result<Followed, StoreError> {
    let mut raw = raw_state(dirs)?;
    let user = user.to_string();
    let between = raw.contains_key(COMING);
    let front = text(&raw, FRONT);
    if !is_on(&raw, EACH) || !between && front.as_ref() == Some(&user) {
        return Ok(Followed::Same);
    }
    if !between && front.is_none() {
        save_older(&user, &raw, dirs)?;
        arrived(&user, None, false, dirs)?;
        return Ok(Followed::Same);
    }
    leave(&mut raw, dirs)?;
    let own = kept(&user, &raw, dirs);
    raw.insert(COMING.to_owned(), Value::String(user.clone()));
    save_state(&raw, dirs)?;
    let Some(own) = own else {
        arrived(&user, None, false, dirs)?;
        return Ok(Followed::Same);
    };
    let song = own.and_then(|own| {
        wear(&own.worn, dirs, installed)?;
        Ok(own.song)
    });
    if let Ok(song) = song {
        arrived(&user, Some(song), false, dirs)?;
        return Ok(Followed::Changed);
    }
    wear(&Worn::default(), dirs, installed)?;
    arrived(&user, Some(false), true, dirs)?;
    Ok(Followed::Unread)
}

pub fn set_each(on: bool, user: Option<u64>, dirs: &Dirs) -> Result<Older, StoreError> {
    let mut raw = raw_state(dirs)?;
    if is_on(&raw, EACH) == on {
        return Ok(Older::Nothing);
    }
    let mut saved = Older::Nothing;
    if on {
        raw.remove(FRONT);
        if let Some(user) = user.map(|user| user.to_string()) {
            saved = save_older(&user, &raw, dirs)?;
            raw.insert(FRONT.to_owned(), Value::String(user));
        }
    } else {
        let _ = leave(&mut raw, dirs);
        raw.remove(FRONT);
    }
    raw.remove(COMING);
    raw.remove(UNREAD);
    raw.insert(EACH.to_owned(), Value::Bool(on));
    save_state(&raw, dirs)?;
    forget_safe(dirs);
    Ok(saved)
}

fn live(raw: &Map<String, Value>) -> Option<String> {
    text(raw, FRONT)
        .filter(|_| is_on(raw, EACH) && !raw.contains_key(COMING) && !is_on(raw, UNREAD))
}

pub(crate) fn rescue(
    theme: &str,
    raw: &mut Map<String, Value>,
    dirs: &Dirs,
) -> Result<(), StoreError> {
    let front = live(raw);
    let Some(kept) = raw.get_mut(KEPT).and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let mut moved = Vec::new();
    for (user, entry) in kept.iter_mut() {
        let Some(entry) = entry.as_object_mut() else {
            continue;
        };
        if front.as_ref() == Some(user) || text(entry, THEME).as_deref() != Some(theme) {
            continue;
        }
        match make_safe(Some(theme), &file(user, dirs), &older(user), dirs)? {
            Safe::Theme(slug) => {
                entry.insert(THEME.to_owned(), Value::String(Id::Mine(slug).to_string()));
            }
            Safe::Nothing | Safe::Aside => {
                entry.remove(THEME);
            }
        }
        entry.insert(LOOK.to_owned(), Value::Bool(false));
        moved.push(user.clone());
    }
    if moved.is_empty() {
        return Ok(());
    }
    save_state(raw, dirs)?;
    for user in moved {
        let _ = hold_as(&format!("{FILE}{user}"), None, dirs);
    }
    Ok(())
}

#[must_use]
pub fn elsewhere(slug: &str, user: Option<u64>, dirs: &Dirs) -> Option<bool> {
    let raw = raw_state(dirs).ok()?;
    let id = Id::Mine(slug.to_owned()).to_string();
    let front = if is_on(&raw, EACH) {
        live(&raw)
    } else {
        user.map(|user| user.to_string())
    };
    raw.get(KEPT)?
        .as_object()?
        .iter()
        .filter(|(user, _)| front.as_ref() != Some(user))
        .filter_map(|(_, entry)| entry.as_object())
        .filter(|entry| text(entry, THEME).as_deref() == Some(id.as_str()))
        .map(|entry| is_on(entry, LOOK))
        .reduce(|one, other| one || other)
}
