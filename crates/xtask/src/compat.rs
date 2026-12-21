use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args;
use plumecord_discovery::{DiscordChannel, find_installs, installed_builds};
use plumecord_update::{
    DISCORD_BUILDS, DiscordBuilds, FileEntry, Manifest, SafePath, Sha256Hex, TrustStore,
    asset_name, verify_file, verify_manifest,
};
use semver::Version;

use crate::discord::{CHECK_TIME, Current, Next, listed, next_release, run_bounded};
use crate::dist::{reset, supported_line};
use crate::release::write_manifest;
use crate::sunbird::{io_err, root};
use crate::{XtaskError, parse_discord_build};

const MANIFEST: &str = "manifest.json";
const SIGNATURE: &str = "manifest.json.minisig";
pub const LAUNCHER: &str = "plumecord.exe";
const REFUSED: i32 = 3;

#[derive(Debug, Args)]
pub struct CompatArgs {
    #[arg(
        long,
        help = "The last published release: a signed dist/release style directory"
    )]
    pub from: PathBuf,
    #[arg(
        long = "exe",
        value_parser = parse_exe,
        value_name = "CHANNEL=VERSION=PATH",
        help = "A new Discord build, only read. Without one, the installed builds are used"
    )]
    pub exes: Vec<Build>,
    #[arg(
        long,
        help = "Output directory, the release lands in its release/, defaults to dist/compat"
    )]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub channel: DiscordChannel,
    pub version: Version,
    pub exe: PathBuf,
}

pub fn parse_exe(value: &str) -> Result<Build, String> {
    let shape = "expected <channel>=<version>=<path>, like stable=2.0.101989=C:\\work\\Discord.exe";
    let (channel, rest) = value.split_once('=').ok_or(shape)?;
    let (version, exe) = rest.split_once('=').ok_or(shape)?;
    if exe.is_empty() {
        return Err(shape.to_owned());
    }
    let (channel, version) = parse_discord_build(&format!("{channel}={version}"))?;
    Ok(Build {
        channel,
        version,
        exe: PathBuf::from(exe),
    })
}

fn fail(message: impl Into<String>) -> XtaskError {
    XtaskError::Discord(message.into())
}

#[derive(Debug, Clone)]
pub struct Published {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub builds: DiscordBuilds,
}

fn read(dir: &Path, name: &str) -> Result<Vec<u8>, XtaskError> {
    let path = dir.join(name);
    fs::read(&path).map_err(io_err(path.display().to_string()))
}

fn verified(dir: &Path, entry: &FileEntry) -> Result<Vec<u8>, XtaskError> {
    let name = asset_name(&entry.path);
    let bytes = read(dir, &name)?;
    verify_file(entry, &bytes)
        .map_err(|err| fail(format!("{}: {err}", dir.join(name).display())))?;
    Ok(bytes)
}

pub fn read_published(dir: &Path, trust: &TrustStore) -> Result<Published, XtaskError> {
    let json = read(dir, MANIFEST)?;
    let minisig = String::from_utf8(read(dir, SIGNATURE)?)
        .map_err(|_| fail(format!("{} is not text", dir.join(SIGNATURE).display())))?;
    let manifest = verify_manifest(&json, &minisig, trust)
        .map_err(|err| fail(format!("{}: {err}", dir.join(MANIFEST).display())))?
        .manifest()
        .clone();
    if !manifest
        .files
        .iter()
        .any(|entry| entry.path.as_str() == LAUNCHER)
    {
        return Err(fail(format!("the release lists no {LAUNCHER}")));
    }
    let mut builds = DiscordBuilds::default();
    for entry in &manifest.files {
        let bytes = verified(dir, entry)?;
        if entry.path.as_str() == DISCORD_BUILDS {
            builds = serde_json::from_slice(&bytes)?;
        }
    }
    Ok(Published {
        dir: dir.to_path_buf(),
        manifest,
        builds,
    })
}

impl Published {
    #[must_use]
    pub fn current(&self) -> Current {
        Current {
            channel: self.manifest.channel,
            serial: self.manifest.serial,
            version: self.manifest.version.clone(),
            builds: self.builds.clone(),
        }
    }

    #[must_use]
    pub fn launcher(&self) -> PathBuf {
        self.dir.join(LAUNCHER)
    }

    #[must_use]
    pub fn unlisted<'a>(&self, builds: &'a [Build]) -> Vec<&'a Build> {
        let mut fresh: Vec<&Build> = builds
            .iter()
            .filter(|build| !listed(&self.builds, build.channel, &build.version))
            .collect();
        fresh.sort_by(|a, b| (a.channel.name(), &a.version).cmp(&(b.channel.name(), &b.version)));
        fresh.dedup_by(|a, b| a.channel == b.channel && a.version == b.version);
        fresh
    }

    pub fn next(&self, added: &[&Build]) -> Result<Next, XtaskError> {
        let added: Vec<(DiscordChannel, Version)> = added
            .iter()
            .map(|build| (build.channel, build.version.clone()))
            .collect();
        next_release(&self.current(), &added)
    }

    pub fn write(&self, next: &Next, release: &Path) -> Result<Manifest, XtaskError> {
        let from =
            std::path::absolute(&self.dir).map_err(io_err(self.dir.display().to_string()))?;
        let to = std::path::absolute(release).map_err(io_err(release.display().to_string()))?;
        if from.starts_with(&to) || to.starts_with(&from) {
            return Err(fail(format!(
                "write the release outside {}, not over it",
                from.display()
            )));
        }
        reset(&to)?;
        let mut files: Vec<FileEntry> = Vec::with_capacity(self.manifest.files.len() + 1);
        for entry in &self.manifest.files {
            if entry.path.as_str() == DISCORD_BUILDS {
                continue;
            }
            let path = to.join(asset_name(&entry.path));
            fs::write(&path, verified(&from, entry)?)
                .map_err(io_err(path.display().to_string()))?;
            files.push(entry.clone());
        }
        let json = next.builds.to_json();
        let path: SafePath = DISCORD_BUILDS
            .parse()
            .map_err(|err| fail(format!("{err}")))?;
        let asset = to.join(asset_name(&path));
        fs::write(&asset, &json).map_err(io_err(asset.display().to_string()))?;
        files.push(FileEntry {
            path,
            sha256: Sha256Hex::of(&json),
            size: json.len() as u64,
        });
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let manifest = Manifest {
            schema: self.manifest.schema,
            channel: self.manifest.channel,
            serial: next.serial,
            version: next.version.clone(),
            files,
            downgrade_allowed_from: self.manifest.downgrade_allowed_from.clone(),
            keys: self.manifest.keys.clone(),
        };
        write_manifest(&to, &manifest)?;
        Ok(manifest)
    }
}

#[must_use]
pub fn check_result(code: Option<i32>, output: &str) -> Vec<String> {
    let named: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    match code {
        Some(0) => Vec::new(),
        Some(REFUSED) if !named.is_empty() => named,
        code => vec![format!(
            "the launcher check ended with {}: {}",
            code.map_or_else(|| "no exit code".to_owned(), |code| code.to_string()),
            named.join(" ")
        )],
    }
}

pub fn launcher_check(launcher: &Path, exe: &Path, log: &Path) -> Result<Vec<String>, XtaskError> {
    let (status, output) = run_bounded(
        Command::new(launcher).arg("--check").arg(exe),
        CHECK_TIME,
        log,
    )?;
    let _ = fs::remove_file(log);
    Ok(check_result(status.code(), &output))
}

pub type Check<'a> = dyn FnMut(&Path, &Build) -> Result<Vec<String>, XtaskError> + 'a;

pub fn refusals(
    published: &Published,
    fresh: &[&Build],
    check: &mut Check<'_>,
) -> Result<Vec<String>, XtaskError> {
    let launcher = published.launcher();
    let mut refused = Vec::new();
    for build in fresh {
        let misses = check(&launcher, build)?;
        let name = format!("Discord {} {}", build.channel.name(), build.version);
        if misses.is_empty() {
            println!("ok    {name}");
        } else {
            println!("MISS  {name}: {}", misses.join(", "));
            refused.push(format!("{name}: {}", misses.join(", ")));
        }
    }
    Ok(refused)
}

pub fn compat(
    from: &Path,
    builds: &[Build],
    release: &Path,
    trust: &TrustStore,
    check: &mut Check<'_>,
) -> Result<(Next, Manifest), XtaskError> {
    let published = read_published(from, trust)?;
    for build in builds {
        if listed(&published.builds, build.channel, &build.version) {
            println!(
                "Discord {} {} is already supported",
                build.channel.name(),
                build.version
            );
        }
    }
    let fresh = published.unlisted(builds);
    if fresh.is_empty() {
        return Err(fail(
            "every given Discord build is already supported, nothing to release",
        ));
    }
    let refused = refusals(&published, &fresh, check)?;
    if !refused.is_empty() {
        return Err(fail(format!(
            "a critical locator misses, so this needs a rebuild and nothing was written\n{}",
            refused.join("\n")
        )));
    }
    let next = published.next(&fresh)?;
    let manifest = published.write(&next, release)?;
    Ok((next, manifest))
}

fn installed() -> Vec<Build> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) else {
        return Vec::new();
    };
    find_installs(Path::new(&local))
        .iter()
        .flat_map(installed_builds)
        .map(|install| Build {
            channel: install.channel,
            version: install.version,
            exe: install.exe,
        })
        .collect()
}

pub fn compat_command(args: &CompatArgs) -> Result<(), XtaskError> {
    let trust = TrustStore::pinned();
    if trust.keys().is_empty() {
        return Err(XtaskError::Unpinned);
    }
    let builds = if args.exes.is_empty() {
        installed()
    } else {
        args.exes.clone()
    };
    if builds.is_empty() {
        return Err(fail("no Discord build given with --exe and none installed"));
    }
    let out = std::path::absolute(
        args.out
            .clone()
            .unwrap_or_else(|| root().join("dist").join("compat")),
    )
    .map_err(io_err("compat output directory"))?;
    fs::create_dir_all(&out).map_err(io_err(out.display().to_string()))?;
    let release = out.join("release");
    let (next, manifest) = compat(
        &args.from,
        &builds,
        &release,
        &trust,
        &mut |launcher, build| {
            let log = out.join(format!(
                "check-{}-{}.txt",
                build.channel.name(),
                build.version
            ));
            launcher_check(launcher, &build.exe, &log)
        },
    )?;
    println!("Supported Discord builds: {}", supported_line(&next.builds));
    println!(
        "Wrote {} as {} (serial {}), {} files reused byte for byte",
        release.join(MANIFEST).display(),
        next.version,
        next.serial,
        manifest.files.len() - 1
    );
    println!(
        "Next: cargo xtask sign --manifest {} --key <primary.key>",
        release.join(MANIFEST).display()
    );
    println!(
        "Then optionally cargo xtask setup --dist {}, and publish every file in {} as {}",
        out.display(),
        release.display(),
        next.tag
    );
    Ok(())
}
