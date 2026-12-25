use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use plumecord_discovery::DiscordChannel;
use semver::{BuildMetadata, Prerelease, Version};
use serde::{Deserialize, Serialize};

use crate::XtaskError;
use crate::cache::exclusive;
use crate::discord::{
    CHANNEL_URL, Current, Latest, NEWS, current_release, exe_name, fail, fetch, latest, listed,
    parse_channel,
};
use crate::dist::clean_commit;
use crate::locators::compare::{CompareArgs, Report, Scanner, measure, write};
use crate::publish::{Gh, news, repo_name, run_gh};
use crate::step;
use crate::sunbird::{io_err, root};

const STATE: &str = "state.json";
const WORKFLOW: &str = "release.yml";

#[derive(Debug, Args)]
#[expect(clippy::struct_excessive_bools)]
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
    #[arg(
        long,
        conflicts_with = "sigscan",
        help = "Check with the locators of this commit, and when a new build fits, say how GitHub releases support for it"
    )]
    pub release: bool,
    #[arg(
        long,
        requires = "release",
        help = "Start that run on GitHub. It still waits for the approval before anything is public"
    )]
    pub start: bool,
    #[arg(
        long,
        requires = "release",
        help = "What is new in plain words, one line for each point, when main holds more than support for a new Discord"
    )]
    pub notes: Option<PathBuf>,
}

type Seen = (DiscordChannel, Version);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub version: Version,
    pub fits: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub good: Option<Version>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Version>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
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
        plumecord_import::write_atomic(&path, &serde_json::to_vec_pretty(self)?)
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
            self.settle(version.clone());
        } else if self.good.as_ref() == Some(version) {
            self.good = None;
        }
    }

    pub fn accept(&mut self) -> Option<Version> {
        let checked = self.checked.as_mut()?;
        checked.fits = true;
        let version = checked.version.clone();
        self.settle(version.clone());
        Some(version)
    }

    fn settle(&mut self, version: Version) {
        if self.good.as_ref() != Some(&version) {
            self.before = self.good.replace(version);
        }
    }

    fn keeps(&self, version: &Version) -> bool {
        self.good.as_ref() == Some(version)
            || self.before.as_ref() == Some(version)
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
    [&state.good, &state.before]
        .into_iter()
        .flatten()
        .filter(|good| *good != newest.1)
        .map(|good| build(dir, newest.0, good))
        .find(|exe| exe.is_file())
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
    commit: Option<&str>,
    scanner: &mut Option<Scanner>,
) -> Result<(Version, bool), XtaskError> {
    let dir = cache.join(channel.name());
    fs::create_dir_all(&dir).map_err(io_err(dir.display().to_string()))?;
    let _lock = exclusive(&dir)?;
    let mut state = State::load(&dir)?;
    if args.accept {
        let version = state.accept().ok_or_else(|| {
            XtaskError::Discord(format!("no {} build was checked yet", channel.name()))
        })?;
        state.commit = commit.map(str::to_owned);
        state.save(&dir)?;
        prune(&dir, &state)?;
        println!(
            "Discord {} {version} is recorded as fitting, the next build is compared with it",
            channel.name()
        );
        return Ok((version, true));
    }
    let newest = latest(channel)?;
    let version = &newest.version;
    let report_dir = dir.join(format!("report-{version}"));
    let moved = commit.is_some() && state.commit.as_deref() != commit;
    if let Some(fits) = state.known(version, args.again || moved) {
        println!(
            "Discord {} {version} was checked already, it {}",
            channel.name(),
            if fits {
                "fits".to_owned()
            } else {
                format!("needs work, see {}", report_dir.display())
            }
        );
        return Ok((version.clone(), fits));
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
            out: None,
        },
        scanner,
    )?;
    write(&report, &report_dir)?;
    state.record(version, report.fits());
    state.commit = commit.map(str::to_owned);
    state.save(&dir)?;
    prune(&dir, &state)?;
    print!("{}", summary(channel, version, &report));
    println!("Report in {}", report_dir.display());
    Ok((version.clone(), report.fits()))
}

#[must_use]
pub fn next_version(version: &Version) -> Version {
    let mut next = version.clone();
    next.build = BuildMetadata::EMPTY;
    let counted = version.pre.rsplit_once('.').and_then(|(name, count)| {
        let count = count.parse::<u64>().ok()?.checked_add(1)?;
        Prerelease::new(&format!("{name}.{count}")).ok()
    });
    match counted {
        Some(pre) => next.pre = pre,
        None if version.pre.is_empty() => next.patch += 1,
        None => next.pre = Prerelease::EMPTY,
    }
    next
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub version: Version,
    pub serial: u64,
    pub channels: String,
    pub notes: String,
}

impl Run {
    pub fn plan(
        current: &Current,
        fitting: &[Seen],
        newest: &[Seen],
        notes: &str,
    ) -> Result<Option<Self>, XtaskError> {
        let supported = |(channel, version): &Seen| listed(&current.builds, *channel, version);
        if fitting.iter().all(supported) {
            return Ok(None);
        }
        for build @ (channel, version) in newest {
            let checked = fitting.contains(build);
            let name = channel.name();
            if !checked && fitting.iter().any(|(checked, _)| checked == channel) {
                return Err(fail(format!(
                    "Discord {name} is at {version} by now, check that one"
                )));
            }
            if !checked && !supported(build) {
                return Err(fail(format!(
                    "GitHub builds for Discord {name} {version} too, and it was not checked. Run this again with --channel {name}"
                )));
            }
        }
        Ok(Some(Self {
            version: next_version(&current.version),
            serial: current
                .serial
                .checked_add(1)
                .ok_or_else(|| fail("the release serial is exhausted"))?
                .max(step::SERIAL + 1),
            channels: newest
                .iter()
                .map(|(channel, _)| channel.name())
                .collect::<Vec<_>>()
                .join(","),
            notes: news(notes)?.join("\n"),
        }))
    }

    #[must_use]
    pub fn command(&self, repo: &str) -> Vec<String> {
        let mut args: Vec<String> = ["workflow", "run", WORKFLOW, "-R", repo, "--ref", "main"]
            .map(str::to_owned)
            .into();
        for (name, value) in [
            ("version", self.version.to_string()),
            ("serial", self.serial.to_string()),
            ("channels", self.channels.clone()),
            ("notes", self.notes.clone()),
        ] {
            args.extend(["-f".to_owned(), format!("{name}={value}")]);
        }
        args
    }
}

pub fn on_main(commit: &str, repo: &str, gh: &mut Gh<'_>) -> Result<(), XtaskError> {
    let main = gh(&[
        "api".to_owned(),
        format!("repos/{repo}/commits/main"),
        "--jq".to_owned(),
        ".sha".to_owned(),
    ])?;
    if main.trim() == commit {
        Ok(())
    } else {
        Err(fail(format!(
            "GitHub builds main, which is {}, and this check used {commit}. Push or check out the same commit first",
            main.trim()
        )))
    }
}

fn unreleased(current: &Current, repo: &str, gh: &mut Gh<'_>) -> Result<String, XtaskError> {
    gh(&[
        "api".to_owned(),
        format!("repos/{repo}/compare/v{}...main", current.version),
        "--jq".to_owned(),
        r#".commits[] | "- " + (.commit.message | split("\n")[0])"#.to_owned(),
    ])
}

fn release(
    args: &WatchArgs,
    commit: &str,
    current: &Current,
    fitting: &[Seen],
) -> Result<(), XtaskError> {
    let notes = match &args.notes {
        Some(path) => fs::read_to_string(path).map_err(io_err(path.display().to_string()))?,
        None => NEWS.to_owned(),
    };
    let mut channels = vec![DiscordChannel::Stable];
    channels.extend(
        fitting
            .iter()
            .map(|(channel, _)| *channel)
            .filter(|channel| *channel != DiscordChannel::Stable),
    );
    let newest = channels
        .into_iter()
        .map(|channel| Ok((channel, latest(channel)?.version)))
        .collect::<Result<Vec<_>, XtaskError>>()?;
    let Some(run) = Run::plan(current, fitting, &newest, &notes)? else {
        println!("Nothing new to release");
        return Ok(());
    };
    let repo = repo_name();
    on_main(commit, repo, &mut run_gh)?;
    println!(
        "Plumecord {} serial {} for Discord {}\nmain holds this since {}\n{}",
        run.version,
        run.serial,
        run.channels,
        current.version,
        unreleased(current, repo, &mut run_gh)?.trim_end()
    );
    if !args.start {
        println!(
            "Nothing was started. Run this again with --start, and with --notes when people should read more than \"{NEWS}\""
        );
        return Ok(());
    }
    if clean_commit(&root())? != commit {
        return Err(fail("the repository moved while this was checking"));
    }
    run_gh(&run.command(repo))?;
    println!(
        "Started, see https://github.com/{repo}/actions/workflows/{WORKFLOW}\nWhen it waits for the approval, try its files with `cargo xtask runner fetch <run> --out <folder>`"
    );
    Ok(())
}

pub fn run(args: &WatchArgs) -> Result<(), XtaskError> {
    let cache = args
        .cache
        .clone()
        .unwrap_or_else(|| root().join("target/discord-watch"));
    let cache = std::path::absolute(&cache).map_err(io_err(cache.display().to_string()))?;
    let mut channels = args.channel.clone();
    channels.dedup();
    let commit = if args.release {
        Some(clean_commit(&root())?)
    } else {
        None
    };
    let current = if args.release {
        Some(current_release(CHANNEL_URL)?)
    } else {
        None
    };
    let mut scanner = None;
    let mut fitting = Vec::new();
    let mut work = Vec::new();
    let mut failed = None;
    for channel in channels {
        if let Some(current) = &current
            && !args.accept
            && let Ok(newest) = latest(channel)
            && listed(&current.builds, channel, &newest.version)
        {
            println!(
                "Plumecord {} supports Discord {} {} already",
                current.version,
                channel.name(),
                newest.version
            );
            continue;
        }
        match watch(args, &cache, channel, commit.as_deref(), &mut scanner) {
            Ok((version, true)) => fitting.push((channel, version)),
            Ok((_, false)) => work.push(channel.name()),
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
    if let Some(err) = failed {
        return Err(err);
    }
    match commit.zip(current) {
        Some((commit, current)) => release(args, &commit, &current, &fitting),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::slice::from_ref;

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
        assert_eq!(state.before, Some(version("2.0.102170")));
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
        assert_eq!(found(&state), Some(exe.clone()));
        state.record(&version("2.0.2"), true);
        assert_eq!(found(&state), Some(exe));
        state.record(&version("2.0.2"), false);
        assert_eq!(state.good, None);
    }

    fn published(stable: &[&str]) -> Current {
        Current {
            channel: plumecord_update::Channel::Alpha,
            serial: 110,
            version: version("0.1.0-beta.56"),
            builds: plumecord_update::DiscordBuilds {
                stable: stable.iter().map(|build| version(build)).collect(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn the_next_version_counts_the_beta() {
        for (from, to) in [
            ("0.1.0-beta.56", "0.1.0-beta.57"),
            ("0.1.0-beta.56+compat.111", "0.1.0-beta.57"),
            ("0.1.0-beta.99", "0.1.0-beta.100"),
            ("1.0.0", "1.0.1"),
            ("1.0.0-rc", "1.0.0"),
        ] {
            assert_eq!(next_version(&version(from)), version(to));
            assert!(next_version(&version(from)) > version(from));
        }
    }

    #[test]
    fn a_new_build_that_fits_ends_in_a_run_for_it() {
        let stable = (DiscordChannel::Stable, version("2.0.102300"));
        let ptb = (DiscordChannel::Ptb, version("2.0.102154"));
        let current = published(&["2.0.102170"]);
        let run = Run::plan(&current, from_ref(&stable), from_ref(&stable), NEWS)
            .unwrap()
            .unwrap();
        assert_eq!(
            run.command("me/it")[7..],
            [
                "-f",
                "version=0.1.0-beta.57",
                "-f",
                "serial=111",
                "-f",
                "channels=stable",
                "-f",
                "notes=Works with the newest Discord version",
            ]
        );
        let both = [stable.clone(), ptb];
        let run = Run::plan(&current, &both, &both, NEWS).unwrap().unwrap();
        assert_eq!(run.channels, "stable,ptb");
        let before_the_step = Current {
            serial: 108,
            ..current
        };
        let run = Run::plan(&before_the_step, &both, &both, NEWS)
            .unwrap()
            .unwrap();
        assert_eq!(run.serial, 110);
        let supported = published(&["2.0.102170", "2.0.102300"]);
        assert_eq!(
            Run::plan(&supported, from_ref(&stable), from_ref(&stable), NEWS).unwrap(),
            None
        );
    }

    #[test]
    fn no_run_starts_for_a_build_nobody_checked() {
        let stable = |build: &str| (DiscordChannel::Stable, version(build));
        let ptb = (DiscordChannel::Ptb, version("2.0.102154"));
        let current = published(&["2.0.102170"]);
        let refused = |fitting: &[Seen], newest: &[Seen]| {
            Run::plan(&current, fitting, newest, NEWS)
                .unwrap_err()
                .to_string()
        };
        assert!(
            refused(&[stable("2.0.102300")], &[stable("2.0.102301")])
                .contains("is at 2.0.102301 by now")
        );
        assert!(
            refused(from_ref(&ptb), &[stable("2.0.102300"), ptb.clone()])
                .contains("--channel stable")
        );
        let known = [stable("2.0.102170"), ptb.clone()];
        assert!(Run::plan(&current, &[ptb], &known, NEWS).unwrap().is_some());
    }

    #[test]
    fn a_run_needs_the_commit_that_was_checked_on_main() {
        let mut main = |_: &[String]| Ok("abc\n".to_owned());
        assert!(on_main("abc", "me/it", &mut main).is_ok());
        assert!(on_main("def", "me/it", &mut main).is_err());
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
