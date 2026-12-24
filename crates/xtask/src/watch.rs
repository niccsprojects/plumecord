use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use plumecord_discovery::DiscordChannel;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::XtaskError;
use crate::cache::exclusive;
use crate::discord::{Latest, exe_name, fetch, latest, parse_channel};
use crate::locators::compare::{CompareArgs, Report, Scanner, measure, write};
use crate::sunbird::{io_err, root};

const STATE: &str = "state.json";

#[derive(Debug, Args)]
pub struct WatchArgs {
    #[arg(long, value_delimiter = ',', value_parser = parse_channel, default_value = "canary")]
    pub channel: Vec<DiscordChannel>,
    #[arg(
        long,
        help = "Where the downloaded builds and the reports stay, defaults to target/discord-watch"
    )]
    pub cache: Option<PathBuf>,
    #[arg(
        long,
        help = "A Discord exe Plumecord is known to fit, used until a build of the channel is known to fit"
    )]
    pub baseline: Option<PathBuf>,
    #[arg(long, help = "Check the newest build again, after hooks were fixed")]
    pub again: bool,
    #[arg(
        long,
        conflicts_with = "again",
        help = "Record that the build checked last fits now, so the next one is compared with it"
    )]
    pub accept: bool,
    #[arg(
        long,
        help = "An already built sigscan, instead of building one from the patched tree"
    )]
    pub sigscan: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub version: Version,
    pub fits: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub good: Option<Version>,
    pub checked: Option<Checked>,
}

impl State {
    pub fn load(dir: &Path) -> Result<Self, XtaskError> {
        let path = dir.join(STATE);
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(io_err(path.display().to_string())(err)),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), XtaskError> {
        let path = dir.join(STATE);
        let part = path.with_extension("part");
        fs::write(&part, serde_json::to_vec_pretty(self)?)
            .and_then(|()| fs::rename(&part, &path))
            .map_err(io_err(path.display().to_string()))
    }

    #[must_use]
    pub fn known(&self, newest: &Version, again: bool) -> Option<bool> {
        self.checked
            .as_ref()
            .filter(|checked| !again && checked.version == *newest)
            .map(|checked| checked.fits)
    }

    pub fn record(&mut self, version: &Version, fits: bool) {
        self.checked = Some(Checked {
            version: version.clone(),
            fits,
        });
        if fits {
            self.good = Some(version.clone());
        } else if self.good.as_ref() == Some(version) {
            self.good = None;
        }
    }

    pub fn accept(&mut self) -> Option<Version> {
        let checked = self.checked.as_mut()?;
        checked.fits = true;
        self.good = Some(checked.version.clone());
        self.good.clone()
    }

    fn keeps(&self, version: &Version) -> bool {
        self.good.as_ref() == Some(version)
            || self
                .checked
                .as_ref()
                .is_some_and(|checked| checked.version == *version)
    }
}

pub fn prune(dir: &Path, state: &State) -> Result<(), XtaskError> {
    let context = || dir.display().to_string();
    for entry in fs::read_dir(dir).map_err(io_err(context()))? {
        let entry = entry.map_err(io_err(context()))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let unfinished = name
            .strip_suffix(".part")
            .is_some_and(|name| Version::parse(name).is_ok());
        let old = Version::parse(&name).is_ok_and(|version| !state.keeps(&version));
        if (unfinished || old) && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::remove_dir_all(entry.path()).map_err(io_err(entry.path().display().to_string()))?;
        }
    }
    Ok(())
}

fn build(dir: &Path, channel: DiscordChannel, version: &Version) -> PathBuf {
    dir.join(version.to_string()).join(exe_name(channel))
}

fn download(dir: &Path, latest: &Latest) -> Result<PathBuf, XtaskError> {
    let exe = build(dir, latest.channel, &latest.version);
    if exe.is_file() {
        return Ok(exe);
    }
    println!(
        "Downloading Discord {} {}",
        latest.channel.name(),
        latest.version
    );
    let done = dir.join(latest.version.to_string());
    let part = dir.join(format!("{}.part", latest.version));
    let _ = fs::remove_dir_all(&part);
    fetch(latest, &part)?;
    let _ = fs::remove_dir_all(&done);
    fs::rename(&part, &done).map_err(io_err(done.display().to_string()))?;
    Ok(exe)
}

fn baseline(
    dir: &Path,
    newest: (DiscordChannel, &Version),
    state: &State,
    given: Option<&Path>,
) -> Option<PathBuf> {
    state
        .good
        .as_ref()
        .filter(|good| *good != newest.1)
        .map(|good| build(dir, newest.0, good))
        .filter(|exe| exe.is_file())
        .or_else(|| given.map(Path::to_path_buf))
}

#[must_use]
pub fn summary(channel: DiscordChannel, version: &Version, report: &Report) -> String {
    let name = channel.name();
    if report.fits() {
        return format!("Discord {name} {version} fits, no hook has to change\n");
    }
    let mut out = format!("Discord {name} {version} needs work\n");
    if !report.critical.is_empty() {
        let _ = writeln!(
            out,
            "- Discord would start without Plumecord, critical misses: {}",
            report.critical.join(", ")
        );
    }
    for locator in report.work() {
        let _ = writeln!(out, "- {}: {}", locator.name, locator.verdict.title());
    }
    out
}

fn watch(
    args: &WatchArgs,
    cache: &Path,
    channel: DiscordChannel,
    scanner: &mut Option<Scanner>,
) -> Result<bool, XtaskError> {
    let dir = cache.join(channel.name());
    fs::create_dir_all(&dir).map_err(io_err(dir.display().to_string()))?;
    let _lock = exclusive(&dir)?;
    let mut state = State::load(&dir)?;
    if args.accept {
        let version = state.accept().ok_or_else(|| {
            XtaskError::Discord(format!("no {} build was checked yet", channel.name()))
        })?;
        state.save(&dir)?;
        prune(&dir, &state)?;
        println!(
            "Discord {} {version} is recorded as fitting, the next build is compared with it",
            channel.name()
        );
        return Ok(true);
    }
    let newest = latest(channel)?;
    let version = &newest.version;
    let report_dir = dir.join(format!("report-{version}"));
    if let Some(fits) = state.known(version, args.again) {
        println!(
            "Discord {} {version} was checked already, it {}",
            channel.name(),
            if fits {
                "fits".to_owned()
            } else {
                format!("needs work, see {}", report_dir.display())
            }
        );
        return Ok(fits);
    }
    let from =
        baseline(&dir, (channel, version), &state, args.baseline.as_deref()).ok_or_else(|| {
            XtaskError::Discord(format!(
                "no other {} build is known to fit, name one with --baseline <Discord.exe>",
                channel.name()
            ))
        })?;
    let exe = download(&dir, &newest)?;
    let scanner = match scanner {
        Some(scanner) => scanner,
        none => none.insert(Scanner::new(args.sigscan.as_deref())?),
    };
    let report = measure(
        &CompareArgs {
            from,
            to: exe,
            only: Vec::new(),
            sigscan: None,
            from_check: None,
            to_check: None,
            out: None,
        },
        scanner,
    )?;
    write(&report, &report_dir)?;
    state.record(version, report.fits());
    state.save(&dir)?;
    prune(&dir, &state)?;
    print!("{}", summary(channel, version, &report));
    println!("Report in {}", report_dir.display());
    Ok(report.fits())
}

pub fn run(args: &WatchArgs) -> Result<(), XtaskError> {
    let cache = args
        .cache
        .clone()
        .unwrap_or_else(|| root().join("target/discord-watch"));
    let cache = std::path::absolute(&cache).map_err(io_err(cache.display().to_string()))?;
    let mut channels = args.channel.clone();
    channels.dedup();
    let mut scanner = None;
    let mut work = Vec::new();
    let mut failed = None;
    for channel in channels {
        match watch(args, &cache, channel, &mut scanner) {
            Ok(true) => {}
            Ok(false) => work.push(channel.name()),
            Err(err) => {
                eprintln!("{}: {err}", channel.name());
                failed = Some(err);
            }
        }
    }
    if !work.is_empty() {
        return Err(XtaskError::WorkToDo(format!(
            "Discord {} needs work",
            work.join(" and ")
        )));
    }
    failed.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::locators::compare::{Compared, Verdict};

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn a_build_is_checked_once_until_it_is_asked_again() {
        let mut state = State::default();
        let build = version("2.0.102200");
        assert_eq!(state.known(&build, false), None);
        state.record(&build, false);
        assert_eq!(state.known(&build, false), Some(false));
        assert_eq!(state.known(&build, true), None);
        assert_eq!(state.known(&version("2.0.102201"), false), None);
    }

    #[test]
    fn only_a_build_that_fits_becomes_the_one_to_compare_with() {
        let mut state = State::default();
        assert_eq!(state.accept(), None);
        state.record(&version("2.0.102170"), true);
        state.record(&version("2.0.102200"), false);
        assert_eq!(state.good, Some(version("2.0.102170")));
        assert_eq!(state.accept(), Some(version("2.0.102200")));
        assert_eq!(state.known(&version("2.0.102200"), false), Some(true));
    }

    #[test]
    fn the_cache_keeps_the_good_build_and_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for name in [
            "2.0.1",
            "2.0.2",
            "2.0.3",
            "2.0.4.part",
            "report-2.0.1",
            "notes",
        ] {
            fs::create_dir(path(name)).unwrap();
        }
        let mut state = State::default();
        state.record(&version("2.0.1"), true);
        state.record(&version("2.0.3"), false);
        state.save(dir.path()).unwrap();
        prune(dir.path(), &state).unwrap();
        let kept = |name: &str| path(name).exists();
        assert!(kept("2.0.1") && kept("2.0.3"));
        assert!(!kept("2.0.2") && !kept("2.0.4.part"));
        assert!(kept("report-2.0.1") && kept("notes"));
        assert_eq!(State::load(dir.path()).unwrap(), state);
    }

    #[test]
    fn a_good_build_goes_before_the_given_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let given = Path::new("Discord.exe");
        let mut state = State::default();
        let found = |state: &State| {
            let newest = version("2.0.2");
            baseline(
                dir.path(),
                (DiscordChannel::Canary, &newest),
                state,
                Some(given),
            )
        };
        assert_eq!(found(&state), Some(given.to_path_buf()));
        state.record(&version("2.0.1"), true);
        assert_eq!(found(&state), Some(given.to_path_buf()));
        let exe = build(dir.path(), DiscordChannel::Canary, &version("2.0.1"));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"MZ").unwrap();
        assert_eq!(found(&state), Some(exe));
        state.record(&version("2.0.2"), true);
        assert_eq!(found(&state), Some(given.to_path_buf()));
        state.record(&version("2.0.2"), false);
        assert_eq!(state.good, None);
    }

    #[test]
    fn a_build_with_work_names_the_locators() {
        let report = |verdict, critical: &[&str]| Report {
            from: String::new(),
            to: String::new(),
            counts: BTreeMap::new(),
            locators: vec![Compared {
                name: "mana theme".to_owned(),
                verdict,
                findings: Vec::new(),
                unseen: Vec::new(),
                from: String::new(),
                to: String::new(),
            }],
            critical: critical.iter().map(|&name| name.to_owned()).collect(),
            seconds: 0.0,
        };
        let build = version("2.0.102200");
        let text = |report: &Report| summary(DiscordChannel::Canary, &build, report);
        assert_eq!(
            text(&report(Verdict::MovedOnly, &[])),
            "Discord canary 2.0.102200 fits, no hook has to change\n"
        );
        assert_eq!(
            text(&report(Verdict::ChangedShape, &[])),
            "Discord canary 2.0.102200 needs work\n- mana theme: Changed shape\n"
        );
        let missed = report(Verdict::StillMissing, &["native modal"]);
        assert!(!missed.fits());
        assert!(text(&missed).contains("critical misses: native modal"));
    }
}
