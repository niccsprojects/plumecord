use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};
use plumecord_discovery::DiscordChannel;
use plumecord_update::{
    Channel, DISCORD_BUILDS, DiscordBuilds, FileEntry, Sha256Hex, TrustStore, asset_name,
    fetch_files, published_name, verify_file, verify_manifest,
};
use semver::{BuildMetadata, Version};
use serde::{Deserialize, Serialize};

use crate::compat::{self, MANIFEST, SIGNATURE};
use crate::dist::{self, discord_builds};
use crate::locators::compare::{self, CompareArgs};
use crate::locators::{self, parse_rows};
use crate::publish::{repo_name, run_gh};
use crate::sunbird::{io_err, root};
use crate::watch::{self, WatchArgs};
use crate::{XtaskError, parse_discord_build};

pub const CHANNEL_URL: &str = "https://github.com/niccsprojects/plumecord/releases/latest/download";
pub const CHANNELS: [DiscordChannel; 3] = [
    DiscordChannel::Stable,
    DiscordChannel::Ptb,
    DiscordChannel::Canary,
];
const MANIFEST_CAP: u64 = 64 << 10;
const RELEASE_CAP: u64 = 1 << 20;
const ASSET_TIME: Duration = Duration::from_mins(10);
const PACKAGE_CAP: u64 = 1 << 30;
pub const EXE_CAP: u64 = 1 << 30;
const SHORT: Duration = Duration::from_secs(30);
const PACKAGE_TIME: Duration = Duration::from_mins(20);
const SCAN_TIME: Duration = Duration::from_mins(20);
pub(crate) const CHECK_TIME: Duration = Duration::from_mins(5);
pub(crate) const NEWS: &str = "Works with the newest Discord version";
const BODY_CAP: usize = 60_000;

#[derive(Debug, Subcommand)]
pub enum DiscordCmd {
    #[command(
        about = "Download Discord's latest package of a channel, check its hash and extract only its exe"
    )]
    Fetch {
        #[arg(value_parser = parse_discord_build, value_name = "CHANNEL=VERSION")]
        build: (DiscordChannel, Version),
        #[arg(
            long,
            help = "Directory for the exe, keep it outside anything published"
        )]
        out: PathBuf,
    },
    #[command(
        about = "Run sigscan over a Discord exe and sort its locators into critical and feature"
    )]
    Scan {
        exe: PathBuf,
        #[arg(long, help = "Also write the report as markdown here")]
        report: Option<PathBuf>,
    },
    #[command(
        about = "Compare every function the locators find in two Discord builds, and say which hooks no longer fit"
    )]
    Compare(CompareArgs),
    #[command(
        about = "Ask Discord for its newest build once, compare it with the last one that fits, exit 0 if it fits and 2 if there is work"
    )]
    Watch(WatchArgs),
    #[command(
        about = "Look for Discord builds the published release does not list, and write a report for each one without an issue"
    )]
    Look(LookArgs),
}

#[derive(Debug, Args)]
pub struct LookArgs {
    #[arg(long, value_delimiter = ',', value_parser = parse_channel, default_value = "stable,canary")]
    pub channel: Vec<DiscordChannel>,
    #[arg(
        long,
        help = "Directory for the reports, cleared first. The first line of each is the title of its issue"
    )]
    pub out: PathBuf,
}

pub fn parse_channel(value: &str) -> Result<DiscordChannel, String> {
    CHANNELS
        .into_iter()
        .find(|channel| channel.name() == value)
        .ok_or_else(|| "expected stable, ptb or canary".to_owned())
}

pub(crate) fn fail(message: impl Into<String>) -> XtaskError {
    XtaskError::Discord(message.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latest {
    pub channel: DiscordChannel,
    pub version: Version,
    pub sha256: Sha256Hex,
    pub url: String,
}

#[must_use]
pub fn manifest_url(channel: DiscordChannel) -> String {
    format!(
        "https://discord.com/api/updates/distributions/phoenix/manifests/latest?channel={}&platform=win&arch=x64",
        channel.name()
    )
}

#[must_use]
pub fn package_url(channel: DiscordChannel, version: &Version) -> String {
    let name = channel.name();
    format!("https://{name}.dl2.discordapp.net/distro/phoenix/{name}/win/x64/{version}/full.distro")
}

#[must_use]
pub fn official(url: &str) -> bool {
    let Some((host, path)) = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    let plain = !url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\');
    let allowed = if host == "discord.com" {
        path.starts_with("api/updates/distributions/phoenix/manifests/latest?")
    } else {
        CHANNELS
            .iter()
            .any(|channel| host == format!("{}.dl2.discordapp.net", channel.name()))
            && path.starts_with("distro/phoenix/")
            && !path.contains(['?', '#', '@'])
    };
    plain && allowed
}

#[must_use]
pub const fn exe_name(channel: DiscordChannel) -> &'static str {
    match channel {
        DiscordChannel::Stable => "Discord.exe",
        DiscordChannel::Ptb => "DiscordPTB.exe",
        DiscordChannel::Canary => "DiscordCanary.exe",
    }
}

pub fn parse_latest(channel: DiscordChannel, json: &[u8]) -> Result<Latest, String> {
    #[derive(Deserialize)]
    struct Feed {
        full: Full,
    }
    #[derive(Deserialize)]
    struct Full {
        host_version: Vec<u64>,
        package_sha256: String,
        url: String,
    }
    let name = channel.name();
    let Feed { full } =
        serde_json::from_slice(json).map_err(|err| format!("Discord's {name} manifest: {err}"))?;
    let &[major, minor, patch] = full.host_version.as_slice() else {
        return Err(format!(
            "Discord's {name} manifest has the host version {:?}",
            full.host_version
        ));
    };
    let version = Version::new(major, minor, patch);
    let sha256 = Sha256Hex::try_from(full.package_sha256)
        .map_err(|err| format!("Discord's {name} manifest: {err}"))?;
    let expected = package_url(channel, &version);
    if full.url != expected || !official(&full.url) {
        return Err(format!(
            "Discord's {name} manifest names the package {}, expected {expected}",
            full.url
        ));
    }
    Ok(Latest {
        channel,
        version,
        sha256,
        url: full.url,
    })
}

fn curl(cap: u64, time: Duration, follow: bool) -> Command {
    let mut command = Command::new("curl");
    command
        .args(["--disable", "--silent", "--show-error", "--fail"])
        .args(["--proto", "=https", "--tlsv1.2", "--max-time"])
        .arg(time.as_secs().to_string())
        .arg("--max-filesize")
        .arg(cap.to_string());
    if follow {
        command.args(["--location", "--max-redirs", "5", "--proto-redir", "=https"]);
    } else {
        command.args(["--max-redirs", "0"]);
    }
    command
}

fn get(url: &str, cap: u64, follow: bool) -> Result<Vec<u8>, XtaskError> {
    get_within(url, cap, SHORT, follow)
}

fn get_within(url: &str, cap: u64, time: Duration, follow: bool) -> Result<Vec<u8>, XtaskError> {
    let output = curl(cap, time, follow)
        .arg(url)
        .output()
        .map_err(io_err("curl"))?;
    if !output.status.success() {
        return Err(fail(format!(
            "GET {url} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    if output.stdout.len() as u64 > cap {
        return Err(fail(format!("{url} is larger than {cap} bytes")));
    }
    Ok(output.stdout)
}

fn official_or_refuse(url: &str) -> Result<(), XtaskError> {
    if official(url) {
        Ok(())
    } else {
        Err(fail(format!(
            "refusing {url}: not an official Discord host"
        )))
    }
}

pub fn latest(channel: DiscordChannel) -> Result<Latest, XtaskError> {
    let url = manifest_url(channel);
    official_or_refuse(&url)?;
    parse_latest(channel, &get(&url, MANIFEST_CAP, false)?).map_err(fail)
}

pub fn extract_exe(
    archive: impl Read,
    name: &str,
    out: &Path,
    cap: u64,
) -> Result<PathBuf, XtaskError> {
    let wanted = format!("files/{name}");
    let context = || format!("reading the package for {name}");
    let mut archive = tar::Archive::new(archive);
    for entry in archive.entries().map_err(io_err(context()))? {
        let mut entry = entry.map_err(io_err(context()))?;
        if !entry.header().entry_type().is_file()
            || entry.path_bytes().as_ref() != wanted.as_bytes()
        {
            continue;
        }
        let path = out.join(name);
        let mut file = File::create(&path).map_err(io_err(path.display().to_string()))?;
        let copied = io::copy(&mut (&mut entry).take(cap + 1), &mut file)
            .map_err(io_err(path.display().to_string()))?;
        drop(file);
        if copied > cap {
            let _ = fs::remove_file(&path);
            return Err(fail(format!("{wanted} is larger than {cap} bytes")));
        }
        return Ok(path);
    }
    Err(fail(format!("the package holds no {wanted}")))
}

pub fn fetch(latest: &Latest, out: &Path) -> Result<PathBuf, XtaskError> {
    official_or_refuse(&latest.url)?;
    fs::create_dir_all(out).map_err(io_err(out.display().to_string()))?;
    let package = out.join("full.distro");
    let result = (|| {
        let status = curl(PACKAGE_CAP, PACKAGE_TIME, false)
            .arg("--output")
            .arg(&package)
            .arg(&latest.url)
            .status()
            .map_err(io_err("curl"))?;
        if !status.success() {
            return Err(fail(format!(
                "downloading {} failed with {status}",
                latest.url
            )));
        }
        let size = fs::metadata(&package)
            .map_err(io_err(package.display().to_string()))?
            .len();
        if size > PACKAGE_CAP {
            return Err(fail(format!(
                "{} is larger than {PACKAGE_CAP} bytes",
                latest.url
            )));
        }
        let got =
            Sha256Hex::of(&fs::read(&package).map_err(io_err(package.display().to_string()))?);
        if got != latest.sha256 {
            return Err(fail(format!(
                "{} has the SHA-256 {got}, Discord's manifest gives {}",
                latest.url, latest.sha256
            )));
        }
        let file = File::open(&package).map_err(io_err(package.display().to_string()))?;
        extract_exe(
            brotli_decompressor::Decompressor::new(file, 1 << 16),
            exe_name(latest.channel),
            out,
            EXE_CAP,
        )
    })();
    let _ = fs::remove_file(&package);
    result
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scan {
    pub critical: Vec<Row>,
    pub feature: Vec<Row>,
}

impl Scan {
    #[must_use]
    pub fn passes(&self) -> bool {
        !self.critical.is_empty() && self.critical.iter().all(|row| row.ok)
    }
}

#[must_use]
pub fn parse_critical(source: &str) -> Vec<String> {
    source
        .find("pub const CRITICAL")
        .map(|start| &source[start..])
        .and_then(|rest| rest.find('=').map(|eq| &rest[eq..]))
        .and_then(|body| body.find("];").map(|end| &body[..end]))
        .map_or_else(Vec::new, |list| {
            list.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect()
        })
}

#[must_use]
pub fn parse_check(output: &str, critical: &[String]) -> Scan {
    let mut feature: Vec<Row> = parse_rows(output)
        .into_iter()
        .map(|row| Row {
            name: row.name,
            ok: row.ok,
            detail: row.detail,
        })
        .collect();
    let critical = critical
        .iter()
        .map(|name| {
            feature
                .iter()
                .position(|row| row.name == *name)
                .map_or_else(
                    || Row {
                        name: name.clone(),
                        ok: false,
                        detail: "not reported by sigscan".to_owned(),
                    },
                    |at| feature.remove(at),
                )
        })
        .collect();
    Scan { critical, feature }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Publish,
    Block,
}

#[must_use]
pub fn verdict(scan: &Scan) -> Verdict {
    if scan.passes() {
        Verdict::Publish
    } else {
        Verdict::Block
    }
}

#[must_use]
pub fn entries(builds: &DiscordBuilds) -> Vec<(DiscordChannel, Version)> {
    [
        (DiscordChannel::Stable, &builds.stable),
        (DiscordChannel::Ptb, &builds.ptb),
        (DiscordChannel::Canary, &builds.canary),
    ]
    .into_iter()
    .flat_map(|(channel, list)| list.iter().map(move |version| (channel, version.clone())))
    .collect()
}

#[must_use]
pub fn listed(builds: &DiscordBuilds, channel: DiscordChannel, version: &Version) -> bool {
    entries(builds).contains(&(channel, version.clone()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Current {
    pub channel: Channel,
    pub serial: u64,
    pub version: Version,
    pub builds: DiscordBuilds,
}

pub fn read_release(
    manifest: &[u8],
    minisig: &str,
    trust: &TrustStore,
    fetch: impl FnOnce(&FileEntry, &[FileEntry]) -> Result<Vec<u8>, XtaskError>,
) -> Result<Current, XtaskError> {
    let verified = verify_manifest(manifest, minisig, trust)
        .map_err(|err| fail(format!("the published manifest: {err}")))?;
    let manifest = verified.manifest();
    let builds = match manifest
        .files
        .iter()
        .find(|entry| entry.path.as_str() == DISCORD_BUILDS)
    {
        Some(entry) => {
            let bytes = fetch(entry, &manifest.files)?;
            verify_file(entry, &bytes)
                .map_err(|err| fail(format!("the published {DISCORD_BUILDS}: {err}")))?;
            serde_json::from_slice(&bytes)?
        }
        None => DiscordBuilds::default(),
    };
    Ok(Current {
        channel: manifest.channel,
        serial: manifest.serial,
        version: manifest.version.clone(),
        builds,
    })
}

pub fn published_file(name: &str, cap: u64) -> Result<Vec<u8>, XtaskError> {
    get_within(&format!("{CHANNEL_URL}/{name}"), cap, ASSET_TIME, true)
}

fn published_files(
    url: &str,
    changed: &[FileEntry],
    listed: &[FileEntry],
) -> Result<BTreeMap<String, Vec<u8>>, XtaskError> {
    fetch_files(changed, listed, &mut |name, cap| {
        get_within(&format!("{url}/{name}"), cap, ASSET_TIME, true).map_err(io::Error::other)
    })
    .map_err(io_err("the published files"))
}

fn published_manifest(url: &str) -> Result<(Vec<u8>, Vec<u8>), XtaskError> {
    let signed = |manifest: &str, signature: &str| {
        Ok((
            get(&format!("{url}/{manifest}"), RELEASE_CAP, true)?,
            get(&format!("{url}/{signature}"), RELEASE_CAP, true)?,
        ))
    };
    signed(published_name(MANIFEST), published_name(SIGNATURE))
        .or_else(|_: XtaskError| signed(MANIFEST, SIGNATURE))
}

pub fn download_release(url: &str, dir: &Path) -> Result<(), XtaskError> {
    let url = url.trim_end_matches('/');
    fs::create_dir_all(dir).map_err(io_err(dir.display().to_string()))?;
    let (manifest, minisig) = published_manifest(url)?;
    let text = String::from_utf8(minisig.clone())
        .map_err(|_| fail("the published signature is not text"))?;
    let verified = verify_manifest(&manifest, &text, &TrustStore::pinned())
        .map_err(|err| fail(format!("the published manifest: {err}")))?;
    let listed = &verified.manifest().files;
    let mut files = published_files(url, listed, listed)?;
    files.insert(MANIFEST.to_owned(), manifest);
    files.insert(SIGNATURE.to_owned(), minisig);
    for (name, bytes) in files {
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(io_err(path.display().to_string()))?;
    }
    Ok(())
}

pub fn current_release(url: &str) -> Result<Current, XtaskError> {
    let url = url.trim_end_matches('/');
    let (manifest, minisig) = published_manifest(url).map_err(|err| {
        fail(format!(
            "{err}\nthe pipeline extends a published release, publish the first one by hand"
        ))
    })?;
    let minisig =
        String::from_utf8(minisig).map_err(|_| fail("the published signature is not text"))?;
    read_release(
        &manifest,
        &minisig,
        &TrustStore::pinned(),
        |entry, listed| {
            published_files(url, std::slice::from_ref(entry), listed)?
                .remove(&asset_name(&entry.path))
                .ok_or_else(|| fail(format!("the release holds no {}", entry.path)))
        },
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Next {
    pub serial: u64,
    pub version: Version,
    pub tag: String,
    pub builds: DiscordBuilds,
}

pub fn next_release(
    current: &Current,
    added: &[(DiscordChannel, Version)],
) -> Result<Next, XtaskError> {
    let serial = current
        .serial
        .checked_add(1)
        .ok_or_else(|| fail("the release serial is exhausted"))?;
    let mut version = current.version.clone();
    version.build =
        BuildMetadata::new(&format!("compat.{serial}")).map_err(|err| fail(err.to_string()))?;
    Ok(Next {
        serial,
        tag: format!("v{version}"),
        version,
        builds: discord_builds(
            entries(&current.builds)
                .into_iter()
                .chain(added.iter().cloned()),
        ),
    })
}

pub(crate) fn run_bounded(
    command: &mut Command,
    limit: Duration,
    log: &Path,
) -> Result<(ExitStatus, String), XtaskError> {
    let label = format!("{command:?}");
    let file = File::create(log).map_err(io_err(log.display().to_string()))?;
    let mut child = command
        .stdout(file)
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(io_err(label.clone()))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(io_err(label.clone()))? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(fail(format!(
                "{label} ran longer than {}s",
                limit.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let output = fs::read(log).map_err(io_err(log.display().to_string()))?;
    Ok((status, String::from_utf8_lossy(&output).into_owned()))
}

pub struct Sigscan {
    exe: PathBuf,
    critical: Vec<String>,
}

pub fn build_sigscan() -> Result<Sigscan, XtaskError> {
    let (exe, critical) = locators::sigscan(|tree| {
        let supported = tree.join("crates/sigs/src/supported.rs");
        let source =
            fs::read_to_string(&supported).map_err(io_err(supported.display().to_string()))?;
        let critical = parse_critical(&source);
        if critical.is_empty() {
            return Err(fail(format!(
                "found no CRITICAL list in {}",
                supported.display()
            )));
        }
        Ok(critical)
    })?;
    Ok(Sigscan { exe, critical })
}

impl Sigscan {
    pub fn built(exe: &Path) -> Result<Self, XtaskError> {
        let critical = compare::told(exe, "critical")?;
        Ok(Self {
            exe: exe.to_path_buf(),
            critical: critical.lines().map(str::to_owned).collect(),
        })
    }

    #[must_use]
    pub fn exe(&self) -> &Path {
        &self.exe
    }

    pub fn scan(&self, exe: &Path) -> Result<(Scan, String), XtaskError> {
        let log = exe.with_extension("check.txt");
        let (_, output) = run_bounded(
            Command::new(&self.exe).arg(exe).arg("check"),
            SCAN_TIME,
            &log,
        )?;
        let _ = fs::remove_file(&log);
        Ok((parse_check(&output, &self.critical), output))
    }

    pub fn ship(&self, exe: &Path, tables: &Path) -> Result<(), XtaskError> {
        fs::create_dir_all(tables).map_err(io_err(tables.display().to_string()))?;
        let log = tables.with_extension("txt");
        let (status, output) = run_bounded(
            Command::new(&self.exe).arg(exe).arg("ship").arg(tables),
            SCAN_TIME,
            &log,
        )?;
        let _ = fs::remove_file(&log);
        if status.success() {
            Ok(())
        } else {
            Err(fail(format!(
                "sigscan could not locate {} for the release: {}",
                exe.display(),
                output.trim()
            )))
        }
    }
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[must_use]
pub fn section(
    heading: &str,
    verdict: Verdict,
    scan: Option<&Scan>,
    refused: Option<&str>,
) -> String {
    let mut out = String::new();
    let state = match verdict {
        Verdict::Publish => "every critical locator passes",
        Verdict::Block => "blocked",
    };
    let _ = writeln!(out, "## {heading}: {state}\n");
    let Some(scan) = scan else {
        return out;
    };
    if let Some(why) = refused {
        let _ = writeln!(out, "{}\n", cell(why));
    }
    out.push_str("| Critical locator | Result | Detail |\n| --- | --- | --- |\n");
    for row in &scan.critical {
        let result = if row.ok { "ok" } else { "MISS" };
        let _ = writeln!(
            out,
            "| {} | {result} | {} |",
            cell(&row.name),
            cell(&row.detail)
        );
    }
    if scan.feature.is_empty() {
        return out;
    }
    let missed: Vec<&Row> = scan.feature.iter().filter(|row| !row.ok).collect();
    let _ = writeln!(
        out,
        "\nFeature locators: {} ok, {} missed\n",
        scan.feature.len() - missed.len(),
        missed.len()
    );
    for row in missed {
        let _ = writeln!(out, "- {}: {}", cell(&row.name), cell(&row.detail));
    }
    out
}

fn append_env_file(var: &str, text: &str) {
    if let Some(path) = std::env::var_os(var) {
        let _ = OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .and_then(|mut file| file.write_all(text.as_bytes()));
    }
}

#[must_use]
pub fn title(latest: &Latest) -> String {
    format!("Discord {} {}", latest.channel.name(), latest.version)
}

#[must_use]
pub fn reported(latest: &Latest, issues: &str) -> bool {
    let (title, channel) = (title(latest), format!("Discord {} ", latest.channel.name()));
    issues
        .lines()
        .filter_map(|line| line.split_once(' '))
        .any(|(state, seen)| {
            seen == title
                || latest.channel != DiscordChannel::Stable
                    && state == "OPEN"
                    && seen.starts_with(&channel)
        })
}

#[must_use]
pub fn report(
    latest: &Latest,
    current: &Version,
    scan: &Scan,
    refused: &[String],
    raw: &str,
) -> String {
    let channel = latest.channel.name();
    let state = if refused.is_empty() {
        format!(
            "Plumecord {current} starts with it, but nobody has tried it yet. Features named below may be missing."
        )
    } else {
        format!(
            "Plumecord {current} doesn't start with it ({}). Where Discord already has this version, it opens without Plumecord until the next release.",
            cell(&refused.join(", "))
        )
    };
    let mut out = format!(
        "{title}\n\nDiscord published a new {channel} version. {state} Plumecord updates itself, so there's nothing you need to do.\n\n{}\nNext step for the maintainer is `cargo xtask discord watch --channel {channel} --release`.\n",
        section(&title(latest), verdict(scan), Some(scan), None),
        title = title(latest),
    );
    let room = BODY_CAP.saturating_sub(out.len() + 64);
    let raw: String = raw.chars().take(room).collect();
    let _ = write!(
        out,
        "\n<details><summary>All locators</summary>\n\n```\n{raw}\n```\n</details>\n"
    );
    out
}

fn look(args: &LookArgs) -> Result<(), XtaskError> {
    let out = std::path::absolute(&args.out).map_err(io_err(args.out.display().to_string()))?;
    dist::reset(&out)?;
    let current = current_release(CHANNEL_URL)?;
    let mut fresh = Vec::new();
    for &channel in &args.channel {
        let latest = latest(channel)?;
        if listed(&current.builds, channel, &latest.version) {
            println!("Plumecord {} lists {}", current.version, title(&latest));
        } else {
            fresh.push(latest);
        }
    }
    if !fresh.is_empty() {
        let issues = run_gh(
            &[
                "issue",
                "list",
                "-R",
                repo_name(),
                "--app",
                "github-actions",
                "--state",
                "all",
                "--limit",
                "200",
                "--json",
                "state,title",
                "--jq",
                r#".[] | "\(.state) \(.title)""#,
            ]
            .map(str::to_owned),
        )?;
        fresh.retain(|latest| !reported(latest, &issues));
    }
    append_env_file("GITHUB_OUTPUT", &format!("found={}\n", !fresh.is_empty()));
    if fresh.is_empty() {
        println!("Nothing new to report");
        return Ok(());
    }
    let work = std::path::absolute(root())
        .map_err(io_err("repository root"))?
        .join("target/discord-look");
    dist::reset(&work)?;
    let result = scan_new(&fresh, &current.version, &work, &out);
    let _ = fs::remove_dir_all(&work);
    result
}

fn scan_new(
    fresh: &[Latest],
    current: &Version,
    work: &Path,
    out: &Path,
) -> Result<(), XtaskError> {
    let published = work.join("published");
    download_release(CHANNEL_URL, &published)?;
    let sigscan = build_sigscan()?;
    for latest in fresh {
        let name = latest.channel.name();
        println!("{} is new", title(latest));
        let exe = fetch(latest, &work.join(name))?;
        let refused = compat::launcher_check(
            &published.join(compat::LAUNCHER),
            &exe,
            &exe.with_extension("launcher.txt"),
        )?;
        let (scan, raw) = sigscan.scan(&exe)?;
        let path = out.join(format!("{name}.md"));
        fs::write(&path, report(latest, current, &scan, &refused, &raw))
            .map_err(io_err(path.display().to_string()))?;
    }
    Ok(())
}

pub fn run(command: &DiscordCmd) -> Result<(), XtaskError> {
    match command {
        DiscordCmd::Fetch { build, out } => {
            let latest = latest(build.0)?;
            if latest.version != build.1 {
                return Err(fail(format!(
                    "Discord serves only its latest {} build, {}",
                    build.0.name(),
                    latest.version
                )));
            }
            println!("{}", fetch(&latest, out)?.display());
            Ok(())
        }
        DiscordCmd::Scan { exe, report } => {
            let (scan, _) = build_sigscan()?.scan(exe)?;
            let verdict = verdict(&scan);
            let text = section(&exe.display().to_string(), verdict, Some(&scan), None);
            print!("{text}");
            if let Some(path) = report {
                fs::write(path, &text).map_err(io_err(path.display().to_string()))?;
            }
            if verdict == Verdict::Block {
                return Err(fail("a critical locator misses this build"));
            }
            Ok(())
        }
        DiscordCmd::Compare(args) => compare::run(args),
        DiscordCmd::Watch(args) => watch::run(args),
        DiscordCmd::Look(args) => look(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_says_nothing_about_who_asks() {
        for follow in [false, true] {
            let command = curl(MANIFEST_CAP, SHORT, follow);
            let args = command
                .get_args()
                .map(|arg| arg.to_string_lossy().to_lowercase())
                .collect::<Vec<_>>();
            assert_eq!(args[0], "--disable");
            for sent in [
                "--user-agent",
                "--header",
                "--referer",
                "--cookie",
                "--user",
            ] {
                assert!(!args.iter().any(|arg| arg == sent), "{args:?}");
            }
            assert!(
                !args.iter().any(|arg| arg.contains("plumecord")),
                "{args:?}"
            );
        }
    }
}
