use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::compat::CompatCache;
use crate::startup::{APPROVED_KEY, RUN_KEY, Registry, Value, turned_off_by_us};
use crate::{CHANNELS, DiscordChannel};

const SETTINGS_MAX: usize = 4096;
const LINK_MAX: usize = 4096;
const LINK_SCHEME: &str = "discord:";
const LAUNCHER_MAX: u64 = 16 * 1024 * 1024;
const CAPABILITY: &[u8] = b"discord-launcher-capability-version=";
const LINKS_SINCE: u32 = 2;
const MINIMIZED: &str = "--start-minimized";
const SIGNER: &[u8] = b"Discord Inc";
const SIGNATURE_MAX: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub channel: DiscordChannel,
    pub root: PathBuf,
    exe_name: &'static str,
}

fn homes(local_app_data: &Path) -> impl Iterator<Item = Home> {
    CHANNELS.iter().map(|&(channel, folder, exe_name)| Home {
        channel,
        root: local_app_data.join(folder),
        exe_name,
    })
}

#[must_use]
pub fn used(local_app_data: &Path, chosen: Option<&Path>, cache: &CompatCache) -> Option<Home> {
    let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    let named = |home: &Home| {
        chosen.is_some_and(|dir| {
            same(dir, &home.root) || dir.parent().is_some_and(|dir| same(dir, &home.root))
        })
    };
    let here = || homes(local_app_data).filter(|home| home.exe().is_file());
    here()
        .find(named)
        .or_else(|| here().find(|home| cache.entry(home.channel).is_some()))
}

impl Home {
    #[must_use]
    pub fn exe(&self) -> PathBuf {
        self.root.join(self.exe_name)
    }

    #[must_use]
    pub fn on_old_app(&self) -> bool {
        read_all(
            &self.root.join("launcher_settings.toml"),
            SETTINGS_MAX as u64,
        )
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|text| chooses_old_app(&text))
            && self.exe().is_file()
            && crate::old_app::newest_app(&self.root)
                .is_some_and(|app| app.join(self.exe_name).is_file())
    }

    #[must_use]
    pub fn link_args(&self, given: &[OsString]) -> Option<Vec<OsString>> {
        let [separator, option, end, link] = given else {
            return None;
        };
        let ours = separator == "--" && option == "--url" && end == "--";
        (ours && safe_link(link.to_str()?) && takes_links(&self.exe()))
            .then(|| vec!["--url".into(), "--".into(), link.clone()])
    }

    #[must_use]
    pub fn sign_in_args(
        &self,
        registry: &impl Registry,
        plumecord_home: &Path,
    ) -> Option<Vec<OsString>> {
        let name = self.exe_name.strip_suffix(".exe")?;
        let Some(Value::Text(command)) = registry.get(RUN_KEY, name) else {
            return None;
        };
        if !turned_off_by_us(registry.get(APPROVED_KEY, name), plumecord_home, name) {
            return None;
        }
        let forwarded = if command.contains(MINIMIZED) {
            "--start-inactive --start-minimized"
        } else {
            "--start-inactive"
        };
        Some(vec![
            "--processStart".into(),
            self.exe_name.into(),
            "--process-start-args".into(),
            forwarded.into(),
        ])
    }
}

fn chooses_old_app(text: &str) -> bool {
    let mut chosen = None;
    for line in text.lines() {
        let line = line.trim_matches([' ', '\t']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        let (key, value) = (key.trim_end(), value.trim_start());
        let plain = !key.is_empty()
            && key
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
        if !plain || (key == "distribution" && chosen.replace(value).is_some()) {
            return false;
        }
    }
    chosen == Some("\"app\"")
}

fn safe_link(link: &str) -> bool {
    link.len() <= LINK_MAX
        && link
            .get(..LINK_SCHEME.len())
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case(LINK_SCHEME))
        && !link
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\\'))
}

fn takes_links(launcher: &Path) -> bool {
    let Some(bytes) = read_all(launcher, LAUNCHER_MAX) else {
        return false;
    };
    bytes
        .windows(CAPABILITY.len())
        .position(|part| part == CAPABILITY)
        .and_then(|at| {
            let rest = &bytes[at + CAPABILITY.len()..];
            let digits = rest
                .iter()
                .take(9)
                .take_while(|b| b.is_ascii_digit())
                .count();
            (rest.get(digits) == Some(&b';')).then(|| std::str::from_utf8(&rest[..digits]).ok())?
        })
        .and_then(|digits| digits.parse::<u32>().ok())
        .is_some_and(|version| version >= LINKS_SINCE)
}

fn read_all(path: &Path, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(most + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= most).then_some(bytes)
}

pub const FOREIGN_DLL: &str =
    "version.dll in Discord's folder is not from Discord, another mod may be loaded";

#[must_use]
pub fn foreign_version_dll(build: &Path) -> bool {
    let dll = build.join("version.dll");
    std::fs::symlink_metadata(&dll).is_ok() && !names_discord_as_signer(&dll).unwrap_or(false)
}

fn names_discord_as_signer(file: &Path) -> Option<bool> {
    let mut file = File::open(file).ok()?;
    let mut word = [0; 4];
    file.seek(SeekFrom::Start(0x3C)).ok()?;
    file.read_exact(&mut word).ok()?;
    let optional = u64::from(u32::from_le_bytes(word)) + 24;
    let mut magic = [0; 2];
    file.seek(SeekFrom::Start(optional)).ok()?;
    file.read_exact(&mut magic).ok()?;
    let directories = match u16::from_le_bytes(magic) {
        0x10B => 96,
        0x20B => 112,
        _ => return None,
    };
    file.seek(SeekFrom::Start(optional + directories + 4 * 8))
        .ok()?;
    file.read_exact(&mut word).ok()?;
    let at = u64::from(u32::from_le_bytes(word));
    file.read_exact(&mut word).ok()?;
    let len = u64::from(u32::from_le_bytes(word));
    if at == 0 || len == 0 || len > SIGNATURE_MAX {
        return Some(false);
    }
    let mut signature = Vec::new();
    file.seek(SeekFrom::Start(at)).ok()?;
    file.take(len).read_to_end(&mut signature).ok()?;
    Some(signature.windows(SIGNER.len()).any(|part| part == SIGNER))
}
