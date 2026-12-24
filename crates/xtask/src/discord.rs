use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};
use plumecord_discovery::DiscordChannel;
use plumecord_update::{
    Channel, DISCORD_BUILDS, DiscordBuilds, Manifest, Sha256Hex, TrustStore, asset_name,
    verify_file, verify_manifest,
};
use semver::{BuildMetadata, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::compat;
use crate::dist::{self, discord_builds};
use crate::locators::compare::{self, CompareArgs};
use crate::release::verify_signed;
use crate::sunbird::{io_err, root, with_patched_at};
use crate::watch::{self, WatchArgs};
use crate::{DistArgs, XtaskError, parse_discord_build};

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
const PLAN: &str = "plan.json";
const REPORT: &str = "report.md";
const BODY_CAP: usize = 60_000;

#[derive(Debug, Subcommand)]
pub enum DiscordCmd {
    #[command(about = "Print Discord's latest Phoenix build per channel from its public manifest")]
    Latest {
        #[arg(long, value_delimiter = ',', value_parser = parse_channel, default_value = "stable,ptb,canary")]
        channel: Vec<DiscordChannel>,
    },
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
        about = "Scan Discord's new builds and build a release when every critical locator passes"
    )]
    Stage(StageArgs),
    #[command(about = "Publish the staged, signed release or open an issue for a blocked build")]
    Publish(PublishArgs),
}

#[derive(Debug, Args)]
pub struct StageArgs {
    #[arg(long, value_delimiter = ',', value_parser = parse_channel, default_value = "stable")]
    pub channel: Vec<DiscordChannel>,
    #[arg(long, help = "Work directory, defaults to target/discord-pipeline")]
    pub out: Option<PathBuf>,
    #[arg(long, default_value = CHANNEL_URL, help = "Release channel holding the published release")]
    pub channel_url: String,
    #[arg(long, help = "Scan and decide only, build nothing")]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct PublishArgs {
    #[arg(
        long,
        help = "Work directory of the stage, defaults to target/discord-pipeline"
    )]
    pub out: Option<PathBuf>,
    #[arg(
        long,
        help = "Print what would be published or reported, change nothing"
    )]
    pub dry_run: bool,
}

#[derive(Debug, Subcommand)]
pub enum DiscordBuildsCmd {
    #[command(about = "Add a Discord build to a discord-builds.json list, once")]
    Add {
        #[arg(value_parser = parse_discord_build, value_name = "CHANNEL=VERSION")]
        build: (DiscordChannel, Version),
        #[arg(long, default_value = DISCORD_BUILDS)]
        file: PathBuf,
    },
}

pub fn parse_channel(value: &str) -> Result<DiscordChannel, String> {
    CHANNELS
        .into_iter()
        .find(|channel| channel.name() == value)
        .ok_or_else(|| "expected stable, ptb or canary".to_owned())
}

fn fail(message: impl Into<String>) -> XtaskError {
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

fn sha256_file(path: &Path) -> Result<Sha256Hex, XtaskError> {
    let mut file = File::open(path).map_err(io_err(path.display().to_string()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(io_err(path.display().to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let hex = hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        });
    Sha256Hex::try_from(hex).map_err(|err| fail(err.to_string()))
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
        let got = sha256_file(&package)?;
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

fn named<'a>(rest: &'a str, name: &str) -> Option<&'a str> {
    let tail = rest.strip_prefix(name)?;
    let pad = 21usize.saturating_sub(name.chars().count()).max(1);
    let cut = tail
        .char_indices()
        .nth(pad)
        .map_or(tail.len(), |(at, _)| at);
    tail[..cut]
        .bytes()
        .all(|byte| byte == b' ')
        .then(|| &tail[cut..])
}

#[must_use]
pub fn parse_check(output: &str, critical: &[String]) -> Scan {
    let rows: Vec<(bool, &str)> = output
        .lines()
        .filter_map(|line| {
            line.strip_prefix("ok    ")
                .map(|rest| (true, rest))
                .or_else(|| line.strip_prefix("MISS  ").map(|rest| (false, rest)))
        })
        .collect();
    let critical_rows = critical
        .iter()
        .map(|name| {
            rows.iter()
                .find_map(|&(ok, rest)| named(rest, name).map(|detail| (ok, detail)))
                .map_or_else(
                    || Row {
                        name: name.clone(),
                        ok: false,
                        detail: "not reported by sigscan".to_owned(),
                    },
                    |(ok, detail)| Row {
                        name: name.clone(),
                        ok,
                        detail: detail.trim().to_owned(),
                    },
                )
        })
        .collect();
    let feature = rows
        .iter()
        .filter(|(_, rest)| critical.iter().all(|name| named(rest, name).is_none()))
        .map(|&(ok, rest)| {
            let (name, detail) = rest.split_once("  ").unwrap_or((rest, ""));
            Row {
                name: name.trim().to_owned(),
                ok,
                detail: detail.trim().to_owned(),
            }
        })
        .collect();
    Scan {
        critical: critical_rows,
        feature,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Skip,
    Publish,
    Block,
}

#[must_use]
pub fn verdict(listed: bool, scan: Option<&Scan>) -> Verdict {
    match scan {
        _ if listed => Verdict::Skip,
        Some(scan) if scan.passes() => Verdict::Publish,
        _ => Verdict::Block,
    }
}

#[must_use]
pub fn overall(verdicts: impl IntoIterator<Item = Verdict>) -> Verdict {
    verdicts.into_iter().max().unwrap_or(Verdict::Skip)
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

#[must_use]
pub fn add_build(
    builds: &DiscordBuilds,
    build: (DiscordChannel, Version),
) -> Option<DiscordBuilds> {
    (!listed(builds, build.0, &build.1))
        .then(|| discord_builds(entries(builds).into_iter().chain([build])))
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
    fetch: impl FnOnce(&str) -> Result<Vec<u8>, XtaskError>,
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
            let bytes = fetch(&asset_name(&entry.path))?;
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

pub fn download_release(url: &str, dir: &Path) -> Result<(), XtaskError> {
    let url = url.trim_end_matches('/');
    fs::create_dir_all(dir).map_err(io_err(dir.display().to_string()))?;
    let manifest = get(&format!("{url}/manifest.json"), RELEASE_CAP, true)?;
    let minisig = get(&format!("{url}/manifest.json.minisig"), RELEASE_CAP, true)?;
    let text = String::from_utf8(minisig.clone())
        .map_err(|_| fail("the published signature is not text"))?;
    let verified = verify_manifest(&manifest, &text, &TrustStore::pinned())
        .map_err(|err| fail(format!("the published manifest: {err}")))?;
    for entry in &verified.manifest().files {
        let name = asset_name(&entry.path);
        let bytes = get_within(&format!("{url}/{name}"), entry.size, ASSET_TIME, true)?;
        let path = dir.join(&name);
        fs::write(&path, bytes).map_err(io_err(path.display().to_string()))?;
    }
    for (name, bytes) in [
        ("manifest.json", &manifest),
        ("manifest.json.minisig", &minisig),
    ] {
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(io_err(path.display().to_string()))?;
    }
    Ok(())
}

pub fn current_release(url: &str) -> Result<Current, XtaskError> {
    let url = url.trim_end_matches('/');
    let manifest = get(&format!("{url}/manifest.json"), RELEASE_CAP, true).map_err(|err| {
        fail(format!(
            "{err}\nthe pipeline extends a published release, publish the first one by hand"
        ))
    })?;
    let minisig = get(&format!("{url}/manifest.json.minisig"), RELEASE_CAP, true)?;
    let minisig =
        String::from_utf8(minisig).map_err(|_| fail("the published signature is not text"))?;
    read_release(&manifest, &minisig, &TrustStore::pinned(), |asset| {
        get(&format!("{url}/{asset}"), RELEASE_CAP, true)
    })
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

fn absolute(path: Option<&Path>) -> Result<PathBuf, XtaskError> {
    let path = path.map_or_else(|| root().join("target/discord-pipeline"), Path::to_path_buf);
    std::path::absolute(&path).map_err(io_err(path.display().to_string()))
}

pub struct Sigscan {
    exe: PathBuf,
    critical: Vec<String>,
}

pub fn build_sigscan() -> Result<Sigscan, XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let target = root.join("target/sunbird");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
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
        dist::cargo(tree, &target, &["-p", "sigscan"])?;
        Ok(Sigscan {
            exe: target
                .join("release")
                .join(format!("sigscan{}", std::env::consts::EXE_SUFFIX)),
            critical,
        })
    })
}

impl Sigscan {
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

#[derive(Debug, Clone)]
pub struct Checked {
    pub latest: Latest,
    pub verdict: Verdict,
    pub scan: Option<Scan>,
    pub raw: String,
    pub refused: Option<String>,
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
        Verdict::Skip => "already supported",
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

impl Checked {
    #[must_use]
    pub fn heading(&self) -> String {
        format!(
            "Discord {} {}",
            self.latest.channel.name(),
            self.latest.version
        )
    }

    #[must_use]
    pub fn section(&self) -> String {
        section(
            &self.heading(),
            self.verdict,
            self.scan.as_ref(),
            self.refused.as_deref(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub action: Verdict,
    pub tag: String,
    pub dry_run: bool,
    pub issues: Vec<Issue>,
}

#[must_use]
pub fn issue(checked: &Checked) -> Issue {
    let mut body = checked.section();
    body.push_str(
        "\nPublishing is blocked until every critical locator passes. Reproduce with `cargo xtask discord fetch` and `cargo xtask discord scan`.\n",
    );
    let room = BODY_CAP.saturating_sub(body.len() + 64);
    let raw: String = checked.raw.chars().take(room).collect();
    let _ = write!(
        body,
        "\n<details><summary>sigscan check</summary>\n\n```\n{raw}\n```\n</details>\n"
    );
    Issue {
        title: format!("{} fails critical locators", checked.heading()),
        body,
    }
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

pub fn stage(args: &StageArgs) -> Result<(), XtaskError> {
    let out = absolute(args.out.as_deref())?;
    fs::create_dir_all(&out).map_err(io_err(out.display().to_string()))?;
    for stale in [PLAN, REPORT] {
        let _ = fs::remove_file(out.join(stale));
    }
    let current = current_release(&args.channel_url)?;
    println!(
        "Published release {} (serial {}) supports {} Discord builds",
        current.version,
        current.serial,
        entries(&current.builds).len()
    );
    let work = out.join("discord");
    let _ = fs::remove_dir_all(&work);
    let result = check_and_build(args, &out, &work, &current);
    let _ = fs::remove_dir_all(&work);
    let (checked, next) = result?;
    let action = overall(checked.iter().map(|checked| checked.verdict));
    let mut report = String::new();
    if action == Verdict::Publish {
        let _ = writeln!(
            report,
            "Plumecord {} (serial {}) adds support for new Discord builds.\n",
            next.version, next.serial
        );
    }
    for checked in &checked {
        report.push_str(&checked.section());
        report.push('\n');
    }
    let plan = Plan {
        action,
        tag: next.tag,
        dry_run: args.dry_run,
        issues: checked
            .iter()
            .filter(|checked| checked.verdict == Verdict::Block)
            .map(issue)
            .collect(),
    };
    let write = |name: &str, bytes: &[u8]| {
        let path = out.join(name);
        fs::write(&path, bytes).map_err(io_err(path.display().to_string()))
    };
    write(REPORT, report.as_bytes())?;
    write(PLAN, &serde_json::to_vec_pretty(&plan)?)?;
    append_env_file("GITHUB_STEP_SUMMARY", &report);
    let action = serde_json::to_value(plan.action)?;
    let action = action.as_str().unwrap_or("block");
    append_env_file(
        "GITHUB_OUTPUT",
        &format!("action={action}\ntag={}\n", plan.tag),
    );
    print!("{report}");
    println!("Decision: {action}, plan in {}", out.join(PLAN).display());
    Ok(())
}

#[must_use]
pub fn passed_unchanged() -> Scan {
    Scan {
        critical: vec![Row {
            name: "published launcher check".to_owned(),
            ok: true,
            detail: "every critical locator passes with the published Plumecord, released without a rebuild".to_owned(),
        }],
        feature: Vec::new(),
    }
}

fn try_compat(
    args: &StageArgs,
    out: &Path,
    work: &Path,
    fresh: &[(Latest, PathBuf)],
) -> Result<Option<Next>, XtaskError> {
    let dir = work.join("published");
    download_release(&args.channel_url, &dir)?;
    let published = compat::read_published(&dir, &TrustStore::pinned())?;
    let builds: Vec<compat::Build> = fresh
        .iter()
        .map(|(latest, exe)| compat::Build {
            channel: latest.channel,
            version: latest.version.clone(),
            exe: exe.clone(),
        })
        .collect();
    let fresh = published.unlisted(&builds);
    let tables = work.join(compat::TABLES);
    dist::reset(&tables)?;
    let mut sigscan = None;
    let refused = compat::refusals(&published, &fresh, &mut |launcher, build| {
        let misses = launcher_misses(launcher, &build.exe)?;
        if misses.is_empty() && !args.dry_run {
            compat::ship_located(&mut sigscan, &dir, &build.exe, &tables)?;
        }
        Ok(misses)
    })?;
    if !refused.is_empty() {
        println!("The published Plumecord refuses a new build, so it is rebuilt from source");
        return Ok(None);
    }
    let next = published.next(&fresh)?;
    if !args.dry_run {
        published.write(&next, &out.join("dist").join("release"), &tables)?;
    }
    Ok(Some(next))
}

fn launcher_misses(launcher: &Path, exe: &Path) -> Result<Vec<String>, XtaskError> {
    compat::launcher_check(launcher, exe, &exe.with_extension("launcher.txt"))
}

fn check_and_build(
    args: &StageArgs,
    out: &Path,
    work: &Path,
    current: &Current,
) -> Result<(Vec<Checked>, Next), XtaskError> {
    let mut checked = Vec::new();
    let mut fresh = Vec::new();
    let mut channels = args.channel.clone();
    channels.sort_by_key(|channel| channel.name());
    channels.dedup();
    for channel in channels {
        let latest = latest(channel)?;
        if listed(&current.builds, channel, &latest.version) {
            println!(
                "Discord {} {} is already supported",
                channel.name(),
                latest.version
            );
            checked.push(Checked {
                latest,
                verdict: Verdict::Skip,
                scan: None,
                raw: String::new(),
                refused: None,
            });
            continue;
        }
        println!(
            "Discord {} {} is new, fetching it",
            channel.name(),
            latest.version
        );
        let exe = fetch(&latest, &work.join(channel.name()))?;
        fresh.push((latest, exe));
    }
    if fresh.is_empty() {
        return Ok((checked, next_release(current, &[])?));
    }
    if let Some(next) = try_compat(args, out, work, &fresh)? {
        checked.extend(fresh.into_iter().map(|(latest, _)| Checked {
            latest,
            verdict: Verdict::Publish,
            scan: Some(passed_unchanged()),
            raw: String::new(),
            refused: None,
        }));
        return Ok((checked, next));
    }
    let sigscan = build_sigscan()?;
    let mut exes = Vec::new();
    for (latest, exe) in fresh {
        let (scan, raw) = sigscan.scan(&exe)?;
        checked.push(Checked {
            verdict: verdict(false, Some(&scan)),
            latest,
            scan: Some(scan),
            raw,
            refused: None,
        });
        exes.push(exe);
    }
    let added: Vec<(DiscordChannel, Version)> = checked
        .iter()
        .filter(|checked| checked.verdict == Verdict::Publish)
        .map(|checked| (checked.latest.channel, checked.latest.version.clone()))
        .collect();
    let next = next_release(current, &added)?;
    if args.dry_run || overall(checked.iter().map(|checked| checked.verdict)) != Verdict::Publish {
        return Ok((checked, next));
    }
    let dist_out = out.join("dist");
    dist::dist(
        &DistArgs {
            channel: current.channel,
            version: next.version.clone(),
            serial: next.serial,
            downgrade_from: Vec::new(),
            add_key: Vec::new(),
            revoke_key: Vec::new(),
            discord_build: entries(&next.builds),
            discord_exe: exes.clone(),
            out: Some(dist_out.clone()),
        },
        &TrustStore::pinned(),
    )?;
    let launcher = dist_out.join("files").join(compat::LAUNCHER);
    for (checked, exe) in checked
        .iter_mut()
        .filter(|checked| checked.scan.is_some())
        .zip(&exes)
    {
        if checked.verdict != Verdict::Publish {
            continue;
        }
        let misses = launcher_misses(&launcher, exe)?;
        if !misses.is_empty() {
            checked.verdict = Verdict::Block;
            checked.refused = Some(format!(
                "the built launcher refused it: {}",
                misses.join(", ")
            ));
        }
    }
    Ok((checked, next))
}

fn gh<I, S>(args: I) -> Result<std::process::Output, XtaskError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new("gh").args(args).output().map_err(io_err("gh"))
}

fn gh_ok(output: &std::process::Output, what: &str) -> Result<String, XtaskError> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(fail(format!(
            "gh {what} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

fn open_issue(out: &Path, index: usize, issue: &Issue, dry_run: bool) -> Result<(), XtaskError> {
    if dry_run {
        println!(
            "Would open the issue \"{}\" unless one is open",
            issue.title
        );
        return Ok(());
    }
    let search = format!("\"{}\" in:title", issue.title);
    let open = gh_ok(
        &gh([
            "issue",
            "list",
            "--state",
            "open",
            "--search",
            &search,
            "--json",
            "title",
            "--jq",
            ".[].title",
        ])?,
        "issue list",
    )?;
    if open.lines().any(|title| title == issue.title) {
        println!("The issue \"{}\" is already open", issue.title);
        return Ok(());
    }
    let body = out.join(format!("issue-{index}.md"));
    fs::write(&body, &issue.body).map_err(io_err(body.display().to_string()))?;
    let mut args: Vec<&OsStr> = ["issue", "create", "--title", &issue.title, "--body-file"]
        .into_iter()
        .map(OsStr::new)
        .collect();
    args.push(body.as_os_str());
    print!("{}", gh_ok(&gh(args)?, "issue create")?);
    Ok(())
}

fn release(out: &Path, plan: &Plan, dry_run: bool) -> Result<(), XtaskError> {
    let dir = out.join("dist").join("release");
    let manifest_path = dir.join("manifest.json");
    if dry_run {
        println!("Would publish {} from {}", plan.tag, dir.display());
        return Ok(());
    }
    verify_signed(&manifest_path, &TrustStore::pinned())?;
    let bytes = fs::read(&manifest_path).map_err(io_err(manifest_path.display().to_string()))?;
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    if !manifest.keys.add.is_empty() || !manifest.keys.revoke.is_empty() {
        return Err(fail(
            "the staged manifest changes keys, the pipeline never publishes key changes",
        ));
    }
    if format!("v{}", manifest.version) != plan.tag {
        return Err(fail(format!(
            "the staged manifest is {}, the plan names {}",
            manifest.version, plan.tag
        )));
    }
    let view = gh([
        "release", "view", &plan.tag, "--json", "isDraft", "--jq", ".isDraft",
    ])?;
    if view.status.success() {
        if String::from_utf8_lossy(&view.stdout).trim() == "true" {
            return Err(fail(format!(
                "a draft release {} is left over from an earlier run, delete it and run again",
                plan.tag
            )));
        }
        println!("{} is already published", plan.tag);
        return Ok(());
    }
    if !String::from_utf8_lossy(&view.stderr).contains("not found") {
        gh_ok(&view, "release view")?;
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map_err(io_err(dir.display().to_string()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    let notes = out.join(REPORT);
    let mut args: Vec<&OsStr> = [
        "release", "create", &plan.tag, "--title", &plan.tag, "--latest",
    ]
    .into_iter()
    .map(OsStr::new)
    .collect();
    args.extend([OsStr::new("--notes-file"), notes.as_os_str()]);
    args.extend(files.iter().map(|path| path.as_os_str()));
    print!("{}", gh_ok(&gh(args)?, "release create")?);
    Ok(())
}

pub fn publish(args: &PublishArgs) -> Result<(), XtaskError> {
    let out = absolute(args.out.as_deref())?;
    let path = out.join(PLAN);
    let plan: Plan =
        serde_json::from_slice(&fs::read(&path).map_err(io_err(path.display().to_string()))?)?;
    if plan.dry_run && !args.dry_run {
        return Err(fail(
            "the plan comes from a dry run, stage again without --dry-run",
        ));
    }
    match plan.action {
        Verdict::Skip => {
            println!("Every scanned Discord build is already supported, nothing to publish");
            Ok(())
        }
        Verdict::Block => plan
            .issues
            .iter()
            .enumerate()
            .try_for_each(|(index, issue)| open_issue(&out, index, issue, args.dry_run)),
        Verdict::Publish => release(&out, &plan, args.dry_run),
    }
}

pub fn run(command: &DiscordCmd) -> Result<(), XtaskError> {
    match command {
        DiscordCmd::Latest { channel } => {
            for &channel in channel {
                let latest = latest(channel)?;
                println!(
                    "{} {} {} {}",
                    channel.name(),
                    latest.version,
                    latest.sha256,
                    latest.url
                );
            }
            Ok(())
        }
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
            let verdict = verdict(false, Some(&scan));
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
        DiscordCmd::Stage(args) => stage(args),
        DiscordCmd::Publish(args) => publish(args),
    }
}

pub fn run_builds(command: &DiscordBuildsCmd) -> Result<(), XtaskError> {
    let DiscordBuildsCmd::Add { build, file } = command;
    let builds = match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => DiscordBuilds::default(),
        Err(err) => return Err(io_err(file.display().to_string())(err)),
    };
    let (channel, version) = build;
    match add_build(&builds, build.clone()) {
        Some(next) => {
            fs::write(file, next.to_json()).map_err(io_err(file.display().to_string()))?;
            println!(
                "Added Discord {} {version} to {}",
                channel.name(),
                file.display()
            );
        }
        None => println!("Discord {} {version} is already listed", channel.name()),
    }
    Ok(())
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
