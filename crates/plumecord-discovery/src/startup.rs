use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const LOGIN_ARG: &str = "--login";
pub const HELPER_ARG: &str = "--helper";
pub const SHORTCUTS_ARG: &str = "--shortcuts";
pub const APP_ID: &str = "Plumecord.Plumecord";
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const RUN_VALUE: &str = "Plumecord";
pub const LINK_KEY: &str = r"Software\Classes\discord\shell\open\command";
pub const APP_ID_KEY: &str = r"Software\Classes\AppUserModelId\Plumecord.Plumecord";
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Plumecord";
pub const UNINSTALL_ARG: &str = "--uninstall";
pub const FIRST_START_VAR: &str = "PLUMECORD_FIRST_START";
pub const STARTUP_RECORD: &str = "discord-startup.json";
pub const ALWAYS_KEY: &str = "always_with_plumecord";
pub const SHORTCUT_FILE: &str = "shortcut-name.txt";
pub const DEFAULT_SHORTCUT: &str = "Plumecord";
const MAX_NAME: usize = 60;
const DISCORD_NAMES: [&str; 7] = [
    "discord",
    "discord ptb",
    "discordptb",
    "discord canary",
    "discordcanary",
    "discord phoenix",
    "discord development",
];
const DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Binary(Vec<u8>),
    Dword(u32),
}

pub trait Registry {
    fn get(&self, key: &str, name: &str) -> Option<Value>;
    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()>;
    fn delete(&self, key: &str, name: &str) -> io::Result<()>;
    fn delete_key(&self, key: &str) -> io::Result<()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordStartup {
    Absent,
    Off,
    On(String),
}

#[must_use]
pub fn discord_run_name(build_exe: &Path) -> Option<String> {
    Some(build_exe.file_stem()?.to_str()?.to_owned())
}

#[must_use]
pub fn discord_startup(registry: &impl Registry, name: &str) -> DiscordStartup {
    let Some(Value::Text(command)) = registry.get(RUN_KEY, name) else {
        return DiscordStartup::Absent;
    };
    match registry.get(APPROVED_KEY, name) {
        Some(Value::Binary(state)) if state.first().is_some_and(|flag| flag & 1 == 1) => {
            DiscordStartup::Off
        }
        _ => DiscordStartup::On(command),
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct TurnedOff {
    before: Option<Vec<u8>>,
    wrote: Vec<u8>,
}

fn startup_record(home: &Path) -> BTreeMap<String, TurnedOff> {
    fs::read(home.join(STARTUP_RECORD))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn turn_off_discord_startup(
    registry: &impl Registry,
    name: &str,
    since_unix: Duration,
    home: Option<&Path>,
) -> io::Result<()> {
    let before = match registry.get(APPROVED_KEY, name) {
        Some(Value::Binary(state)) => Some(state),
        _ => None,
    };
    let mut state = vec![3, 0, 0, 0];
    state.extend(filetime(since_unix).to_le_bytes());
    registry.set(APPROVED_KEY, name, &Value::Binary(state.clone()))?;
    let Some(home) = home else {
        return Ok(());
    };
    let mut record = startup_record(home);
    record
        .entry(name.to_owned())
        .and_modify(|off| off.wrote.clone_from(&state))
        .or_insert(TurnedOff {
            before,
            wrote: state,
        });
    crate::write_atomic(
        &home.join(STARTUP_RECORD),
        &serde_json::to_vec(&record).map_err(io::Error::other)?,
    )
}

#[must_use]
pub fn turned_off_by_us(approved: Option<Value>, home: &Path, name: &str) -> bool {
    let Some(Value::Binary(state)) = approved else {
        return false;
    };
    startup_record(home)
        .get(name)
        .is_some_and(|off| off.wrote == state)
}

pub fn restore_discord_startup(registry: &impl Registry, home: &Path) -> io::Result<()> {
    for (name, off) in startup_record(home) {
        if registry.get(APPROVED_KEY, &name) != Some(Value::Binary(off.wrote)) {
            continue;
        }
        match off.before {
            Some(state) => registry.set(APPROVED_KEY, &name, &Value::Binary(state))?,
            None => registry.delete(APPROVED_KEY, &name)?,
        }
    }
    Ok(())
}

#[must_use]
pub fn filetime(since_unix: Duration) -> u64 {
    u64::try_from(since_unix.as_nanos() / 100)
        .unwrap_or(u64::MAX - FILETIME_UNIX_EPOCH)
        .saturating_add(FILETIME_UNIX_EPOCH)
}

#[must_use]
pub fn login_command(launcher: &Path) -> String {
    format!("\"{}\" {LOGIN_ARG}", launcher.display())
}

pub fn sync_run_entry(registry: &impl Registry, launcher: &Path) -> io::Result<()> {
    let wanted = Value::Text(login_command(launcher));
    if registry.get(RUN_KEY, RUN_VALUE).as_ref() == Some(&wanted) {
        return Ok(());
    }
    registry.set(RUN_KEY, RUN_VALUE, &wanted)
}

#[must_use]
pub fn uninstall_entry(launcher: &Path, home: &Path, version: &str) -> [(&'static str, Value); 8] {
    let text = |value: String| Value::Text(value);
    [
        ("DisplayName", text(DEFAULT_SHORTCUT.to_owned())),
        ("DisplayVersion", text(version.to_owned())),
        ("Publisher", text("Plumecord contributors".to_owned())),
        ("DisplayIcon", text(launcher.display().to_string())),
        ("InstallLocation", text(home.display().to_string())),
        (
            "UninstallString",
            text(format!("\"{}\" {UNINSTALL_ARG}", launcher.display())),
        ),
        ("NoModify", Value::Dword(1)),
        ("NoRepair", Value::Dword(1)),
    ]
}

pub fn sync_uninstall_entry(
    registry: &impl Registry,
    launcher: &Path,
    home: &Path,
    version: &str,
) -> io::Result<()> {
    for (name, value) in uninstall_entry(launcher, home, version) {
        if registry.get(UNINSTALL_KEY, name).as_ref() != Some(&value) {
            registry.set(UNINSTALL_KEY, name, &value)?;
        }
    }
    Ok(())
}

fn channel_root(build_exe: &Path) -> Option<&Path> {
    let build = build_exe.parent()?;
    build.file_name()?.to_str()?.strip_prefix("phoenix-")?;
    build.parent()
}

#[must_use]
pub fn root_launcher(build_exe: &Path) -> Option<PathBuf> {
    let root = channel_root(build_exe)?.join(build_exe.file_name()?);
    root.is_file().then_some(root)
}

#[must_use]
pub fn link_command(exe: &Path) -> String {
    format!("\"{}\" --url -- \"%1\"", exe.display())
}

#[must_use]
pub fn claimed_command(launcher: &Path) -> String {
    format!("\"{}\" -- --url -- \"%1\"", launcher.display())
}

fn names(command: &str, exe: &Path) -> bool {
    command
        .to_lowercase()
        .contains(&format!("\"{}\"", exe.display()).to_lowercase())
}

#[must_use]
pub fn claims(current: Option<&str>, ours: &str, build_exe: &Path) -> bool {
    let Some(current) = current else {
        return true;
    };
    if current.eq_ignore_ascii_case(ours) {
        return false;
    }
    names(current, build_exe)
        || channel_root(build_exe).is_some_and(|root| {
            build_exe
                .file_name()
                .is_some_and(|exe| names(current, &root.join(exe)))
                || names(current, &root.join("Update.exe"))
        })
}

pub fn release_links(
    registry: &impl Registry,
    launcher: &Path,
    build_exe: Option<&Path>,
) -> io::Result<()> {
    let Some(Value::Text(current)) = registry.get(LINK_KEY, "") else {
        return Ok(());
    };
    if !names(&current, launcher) {
        return Ok(());
    }
    build_exe.map_or_else(
        || registry.delete(LINK_KEY, ""),
        |exe| {
            let target = root_launcher(exe).unwrap_or_else(|| exe.to_path_buf());
            registry.set(LINK_KEY, "", &Value::Text(link_command(&target)))
        },
    )
}

pub fn uninstall(
    registry: &impl Registry,
    launcher: &Path,
    home: &Path,
    build_exe: Option<&Path>,
) -> io::Result<()> {
    let run = registry.delete(RUN_KEY, RUN_VALUE);
    let approved = registry.delete(APPROVED_KEY, RUN_VALUE);
    let app_id = registry.delete_key(APP_ID_KEY);
    let links = release_links(registry, launcher, build_exe);
    let startup = restore_discord_startup(registry, home);
    let entry = registry.delete_key(UNINSTALL_KEY);
    run.and(approved)
        .and(app_id)
        .and(links)
        .and(startup)
        .and(entry)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
    Character(char),
    Taken,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("The name is empty."),
            Self::TooLong => write!(f, "Keep the name to at most {MAX_NAME} characters."),
            Self::Character(found) => write!(f, "A shortcut name can't hold {found:?}."),
            Self::Taken => f.write_str("That name belongs to Discord or Windows."),
        }
    }
}

pub fn shortcut_name(input: &str) -> Result<String, NameError> {
    let name = input.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().count() > MAX_NAME {
        return Err(NameError::TooLong);
    }
    if let Some(found) = name
        .chars()
        .find(|c| c.is_control() || r#"<>:"/\|?*"#.contains(*c))
    {
        return Err(NameError::Character(found));
    }
    if name.ends_with('.') {
        return Err(NameError::Character('.'));
    }
    let lower = name.to_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_end();
    let device = DEVICE_NAMES.contains(&stem)
        || ["com", "lpt"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|rest| rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()))
        });
    if device || DISCORD_NAMES.contains(&lower.as_str()) {
        return Err(NameError::Taken);
    }
    Ok(name.to_owned())
}

#[must_use]
pub fn link_file(name: &str) -> String {
    format!("{name}.lnk")
}

#[must_use]
pub fn saved_shortcut_name(home: &Path) -> String {
    std::fs::read_to_string(home.join(SHORTCUT_FILE))
        .ok()
        .and_then(|text| shortcut_name(&text).ok())
        .unwrap_or_else(|| DEFAULT_SHORTCUT.to_owned())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    #[derive(Default)]
    struct Fake(RefCell<BTreeMap<(String, String), Value>>);

    impl Fake {
        fn with(entries: &[(&str, &str, Value)]) -> Self {
            let fake = Self::default();
            for (key, name, value) in entries {
                fake.set(key, name, value).unwrap();
            }
            fake
        }

        fn keys(&self) -> Vec<(String, String)> {
            self.0.borrow().keys().cloned().collect()
        }
    }

    fn id(key: &str, name: &str) -> (String, String) {
        (key.to_lowercase(), name.to_lowercase())
    }

    impl Registry for Fake {
        fn get(&self, key: &str, name: &str) -> Option<Value> {
            self.0.borrow().get(&id(key, name)).cloned()
        }

        fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
            self.0.borrow_mut().insert(id(key, name), value.clone());
            Ok(())
        }

        fn delete(&self, key: &str, name: &str) -> io::Result<()> {
            self.0.borrow_mut().remove(&id(key, name));
            Ok(())
        }

        fn delete_key(&self, key: &str) -> io::Result<()> {
            let key = key.to_lowercase();
            self.0.borrow_mut().retain(|(at, _), _| *at != key);
            Ok(())
        }
    }

    fn text(value: &str) -> Value {
        Value::Text(value.to_owned())
    }

    const LAUNCHER: &str = r"C:\Users\a\AppData\Local\Plumecord\plumecord.exe";
    const BUILD: &str = r"C:\Users\a\AppData\Local\Discord\phoenix-2.0.101652\Discord.exe";
    const ROOT: &str = r"C:\Users\a\AppData\Local\Discord\Discord.exe";

    #[test]
    fn discord_startup_follows_the_run_value_and_task_manager_switch() {
        let run = r#""C:\Users\a\AppData\Local\Discord\Discord.exe" --processStart Discord.exe"#;
        assert_eq!(
            discord_startup(&Fake::default(), "Discord"),
            DiscordStartup::Absent
        );
        let fake = Fake::with(&[(RUN_KEY, "Discord", text(run))]);
        assert_eq!(
            discord_startup(&fake, "Discord"),
            DiscordStartup::On(run.to_owned())
        );
        assert_eq!(
            discord_startup(&fake, "DiscordCanary"),
            DiscordStartup::Absent
        );
        fake.set(APPROVED_KEY, "Discord", &Value::Binary(vec![2, 0, 0, 0]))
            .unwrap();
        assert_eq!(
            discord_startup(&fake, "Discord"),
            DiscordStartup::On(run.to_owned())
        );
        fake.set(APPROVED_KEY, "Discord", &Value::Binary(vec![7; 12]))
            .unwrap();
        assert_eq!(discord_startup(&fake, "Discord"), DiscordStartup::Off);
    }

    #[test]
    fn turning_discord_startup_off_writes_what_task_manager_writes() {
        let run = text(r#""C:\Discord\Discord.exe" --processStart Discord.exe"#);
        let fake = Fake::with(&[(RUN_KEY, "Discord", run.clone())]);
        let now = Duration::from_hours(500_000);
        turn_off_discord_startup(&fake, "Discord", now, None).unwrap();
        let Some(Value::Binary(state)) = fake.get(APPROVED_KEY, "Discord") else {
            panic!("no StartupApproved value");
        };
        assert_eq!(state.len(), 12);
        assert_eq!(state[..4], [3, 0, 0, 0]);
        assert_eq!(
            u64::from_le_bytes(state[4..].try_into().unwrap()),
            filetime(now)
        );
        assert_eq!(filetime(Duration::ZERO), FILETIME_UNIX_EPOCH);
        assert_eq!(fake.get(RUN_KEY, "Discord"), Some(run));
        assert_eq!(discord_startup(&fake, "Discord"), DiscordStartup::Off);
        assert_eq!(
            discord_run_name(Path::new(BUILD)).as_deref(),
            Some("Discord")
        );
    }

    #[test]
    fn the_run_entry_starts_the_launcher_for_login() {
        let fake = Fake::with(&[(RUN_KEY, RUN_VALUE, text(&format!("\"{LAUNCHER}\"")))]);
        sync_run_entry(&fake, Path::new(LAUNCHER)).unwrap();
        assert_eq!(
            fake.get(RUN_KEY, RUN_VALUE),
            Some(text(&format!("\"{LAUNCHER}\" --login")))
        );
        assert_eq!(fake.keys().len(), 1);
    }

    #[test]
    fn links_are_claimed_from_the_build_or_this_installs_root_launcher_only() {
        let ours = claimed_command(Path::new(LAUNCHER));
        let build = Path::new(BUILD);
        assert!(claims(None, &ours, build));
        assert!(!claims(Some(&ours), &ours, build));
        assert!(!claims(Some(&ours.to_uppercase()), &ours, build));
        assert!(claims(Some(&link_command(Path::new(ROOT))), &ours, build));
        assert!(claims(
            Some(&link_command(Path::new(&ROOT.to_lowercase()))),
            &ours,
            build
        ));
        assert!(claims(Some(&link_command(build)), &ours, build));
        assert!(claims(
            Some(
                r#""C:\Users\a\AppData\Local\Discord\Update.exe" --processStart Discord.exe --process-start-args "--url -- \"%1\"""#
            ),
            &ours,
            build
        ));
        for other in [
            r#""C:\Users\a\AppData\Local\DiscordCanary\DiscordCanary.exe" --url -- "%1""#,
            r#""C:\Users\a\AppData\Local\Discord\app-1.0.9274\Discord.exe" --url -- "%1""#,
            r#""C:\Users\a\AppData\Local\DiscordPTB\Update.exe" --processStart DiscordPTB.exe"#,
            r#""C:\Tools\Vesktop.exe" "%1""#,
        ] {
            assert!(!claims(Some(other), &ours, build), "{other}");
        }
        let lone = Path::new(r"C:\Portable\Discord.exe");
        assert!(!claims(Some(&link_command(Path::new(ROOT))), &ours, lone));
    }

    #[test]
    fn released_links_go_back_to_the_root_launcher() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Discord");
        let build = root.join("phoenix-2.0.101652").join("Discord.exe");
        std::fs::create_dir_all(build.parent().unwrap()).unwrap();
        std::fs::write(&build, "").unwrap();
        let launcher = Path::new(LAUNCHER);
        let claimed = text(&claimed_command(launcher));

        let fake = Fake::with(&[(LINK_KEY, "", claimed.clone())]);
        release_links(&fake, launcher, Some(&build)).unwrap();
        assert_eq!(fake.get(LINK_KEY, ""), Some(text(&link_command(&build))));

        std::fs::write(root.join("Discord.exe"), "").unwrap();
        let fake = Fake::with(&[(LINK_KEY, "", claimed.clone())]);
        release_links(&fake, launcher, Some(&build)).unwrap();
        assert_eq!(
            fake.get(LINK_KEY, ""),
            Some(text(&link_command(&root.join("Discord.exe"))))
        );

        let fake = Fake::with(&[(LINK_KEY, "", claimed)]);
        release_links(&fake, launcher, None).unwrap();
        assert_eq!(fake.get(LINK_KEY, ""), None);

        let vesktop = text(r#""C:\Tools\Vesktop.exe" "%1""#);
        let fake = Fake::with(&[(LINK_KEY, "", vesktop.clone())]);
        release_links(&fake, launcher, Some(&build)).unwrap();
        assert_eq!(fake.get(LINK_KEY, ""), Some(vesktop));
    }

    #[test]
    fn uninstall_removes_the_run_entry_app_id_and_links_and_keeps_discords() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Discord");
        let build = root.join("phoenix-2.0.101652").join("Discord.exe");
        std::fs::create_dir_all(build.parent().unwrap()).unwrap();
        std::fs::write(root.join("Discord.exe"), "").unwrap();
        let launcher = Path::new(LAUNCHER);
        let discord_run = text(r#""C:\Discord\Discord.exe" --processStart Discord.exe"#);
        let approved = Value::Binary(vec![3; 12]);
        let fake = Fake::with(&[
            (RUN_KEY, RUN_VALUE, text(&login_command(launcher))),
            (APPROVED_KEY, RUN_VALUE, Value::Binary(vec![2; 12])),
            (RUN_KEY, "Discord", discord_run.clone()),
            (APPROVED_KEY, "Discord", approved.clone()),
            (APP_ID_KEY, "DisplayName", text("Plumecord")),
            (LINK_KEY, "", text(&claimed_command(launcher))),
        ]);
        uninstall(&fake, launcher, dir.path(), Some(&build)).unwrap();
        assert_eq!(fake.get(RUN_KEY, RUN_VALUE), None);
        assert_eq!(fake.get(APPROVED_KEY, RUN_VALUE), None);
        assert_eq!(fake.get(APP_ID_KEY, "DisplayName"), None);
        assert_eq!(
            fake.get(LINK_KEY, ""),
            Some(text(&link_command(&root.join("Discord.exe"))))
        );
        assert_eq!(fake.get(RUN_KEY, "Discord"), Some(discord_run));
        assert_eq!(fake.get(APPROVED_KEY, "Discord"), Some(approved));
        assert_eq!(fake.keys().len(), 3);
    }

    #[test]
    fn uninstall_gives_discord_its_startup_back_only_while_nobody_changed_it() {
        let home = tempfile::tempdir().unwrap();
        let launcher = Path::new(LAUNCHER);
        let run = text(r#""C:\Discord\Discord.exe" --processStart Discord.exe"#);
        let enabled = Value::Binary(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let fake = Fake::with(&[
            (RUN_KEY, "Discord", run.clone()),
            (RUN_KEY, "DiscordCanary", run.clone()),
            (APPROVED_KEY, "DiscordCanary", enabled.clone()),
        ]);
        let now = Duration::from_hours(500_000);
        turn_off_discord_startup(&fake, "Discord", now, Some(home.path())).unwrap();
        turn_off_discord_startup(&fake, "DiscordCanary", now, Some(home.path())).unwrap();
        turn_off_discord_startup(&fake, "DiscordCanary", now * 2, Some(home.path())).unwrap();
        assert_eq!(discord_startup(&fake, "Discord"), DiscordStartup::Off);
        uninstall(&fake, launcher, home.path(), None).unwrap();
        assert_eq!(fake.get(APPROVED_KEY, "Discord"), None);
        assert_eq!(fake.get(APPROVED_KEY, "DiscordCanary"), Some(enabled));
        assert_eq!(
            discord_startup(&fake, "Discord"),
            DiscordStartup::On(r#""C:\Discord\Discord.exe" --processStart Discord.exe"#.to_owned())
        );
        assert_eq!(fake.get(RUN_KEY, "Discord"), Some(run));

        turn_off_discord_startup(&fake, "Discord", now, Some(home.path())).unwrap();
        let user = Value::Binary(vec![3, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9]);
        fake.set(APPROVED_KEY, "Discord", &user).unwrap();
        uninstall(&fake, launcher, home.path(), None).unwrap();
        assert_eq!(fake.get(APPROVED_KEY, "Discord"), Some(user));
    }

    #[test]
    fn the_installed_apps_entry_is_written_once_and_removed_on_uninstall() {
        let home = tempfile::tempdir().unwrap();
        let launcher = Path::new(LAUNCHER);
        let fake = Fake::default();
        sync_uninstall_entry(&fake, launcher, home.path(), "0.1.0-beta.1").unwrap();
        assert_eq!(
            fake.get(UNINSTALL_KEY, "UninstallString"),
            Some(text(&format!("\"{LAUNCHER}\" --uninstall")))
        );
        assert_eq!(
            fake.get(UNINSTALL_KEY, "DisplayName"),
            Some(text("Plumecord"))
        );
        assert_eq!(fake.get(UNINSTALL_KEY, "NoModify"), Some(Value::Dword(1)));
        assert_eq!(fake.keys().len(), 8);
        sync_uninstall_entry(&fake, launcher, home.path(), "0.1.0-beta.2").unwrap();
        assert_eq!(
            fake.get(UNINSTALL_KEY, "DisplayVersion"),
            Some(text("0.1.0-beta.2"))
        );
        assert_eq!(fake.keys().len(), 8);
        uninstall(&fake, launcher, home.path(), None).unwrap();
        assert_eq!(fake.keys(), Vec::<(String, String)>::new());
    }

    #[test]
    fn shortcut_names_are_plumecord_by_default_and_checked() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(saved_shortcut_name(home.path()), "Plumecord");
        std::fs::write(home.path().join(SHORTCUT_FILE), "  Discord (Plumecord)\r\n").unwrap();
        assert_eq!(saved_shortcut_name(home.path()), "Discord (Plumecord)");
        std::fs::write(home.path().join(SHORTCUT_FILE), "a/b").unwrap();
        assert_eq!(saved_shortcut_name(home.path()), "Plumecord");
        assert_eq!(link_file("Plumecord"), "Plumecord.lnk");

        assert_eq!(shortcut_name(" My Discord "), Ok("My Discord".to_owned()));
        assert_eq!(shortcut_name("Plümecörd"), Ok("Plümecörd".to_owned()));
        assert_eq!(shortcut_name("   "), Err(NameError::Empty));
        assert_eq!(shortcut_name(&"x".repeat(61)), Err(NameError::TooLong));
        assert!(shortcut_name(&"x".repeat(60)).is_ok());
        for (name, found) in [
            ("a\\b", '\\'),
            ("..\\x", '\\'),
            ("a:b", ':'),
            ("a*", '*'),
            ("x\ny", '\n'),
            ("end.", '.'),
        ] {
            assert_eq!(
                shortcut_name(name),
                Err(NameError::Character(found)),
                "{name}"
            );
        }
        for name in [
            "Discord",
            "discord canary",
            "DiscordPTB",
            "CON",
            "com1",
            "LPT9",
            "nul",
            "aux.old",
            "con .discord",
            "Com1.a.b",
        ] {
            assert_eq!(shortcut_name(name), Err(NameError::Taken), "{name}");
        }
        assert!(shortcut_name("com10").is_ok());
        assert!(shortcut_name("Discord+").is_ok());
        assert!(shortcut_name("my.aux").is_ok());
        assert_eq!(
            NameError::TooLong.to_string(),
            "Keep the name to at most 60 characters."
        );
    }
}
