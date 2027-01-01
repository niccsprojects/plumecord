use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use plumecord_discovery::{DiscordChannel, test_build};
use plumecord_update::pinned::{BACKUP, CI, PRIMARY, REVOKED, UNSET};
use plumecord_update::{
    Channel, DISCORD_BUILDS, DiscordBuilds, InstallState, KeyChanges, KeyId, Manifest, PACKS,
    TrustStore, asset_name, setup, verify_manifest,
};
use semver::Version;

use crate::compat::{LAUNCHER, launcher_check, read_published};
use crate::discord::{
    CHANNEL_URL, Current, current_release, download_release, entries, fetch, latest, parse_channel,
    published_file,
};
use crate::dist::{Part, clean_commit, dist, dist_from, installed, part, reset};
use crate::publish::{
    Bundle, Gh, INSTALL, MANIFEST, SIGNATURE, SUMS, built_from, bundle, news, page, repo_name,
    run_gh, script_of, serve, try_script, try_updates, upload, works_with,
};
use crate::release::{SETUP_NAME, review, sign_command, verify_signed};
use crate::source::archive_name;
use crate::step::{self, CiKeys};
use crate::sunbird::{io_err, root};
use crate::{DistArgs, SignArgs, XtaskError};

const TOOL: &str = "xtask.exe";
const ARTIFACT: &str = "built";
const WORKFLOW: &str = ".github/workflows/release.yml";

#[derive(Debug, Subcommand)]
pub enum RunnerCmd {
    #[command(about = "Build one half of a release, so GitHub can do both at the same time")]
    Part(PartArgs),
    #[command(about = "Build an unsigned release for the newest Discord, on GitHub's runner")]
    Build(BuildArgs),
    #[command(about = "Sign the manifest with the CI key, or take a signature made elsewhere")]
    Sign(RunnerSignArgs),
    #[command(about = "Pack the setup from the signed release and write its page")]
    Pack(PackArgs),
    #[command(about = "Try the update with these files and publish them")]
    Publish(PackArgs),
    #[command(about = "Build a folder to try this commit from, that never installs or updates")]
    Test(TestArgs),
    #[command(about = "Get the files a run on GitHub built and check where they come from")]
    Fetch(FetchArgs),
}

#[derive(Debug, Args)]
pub struct NextArgs {
    #[arg(long)]
    pub version: Version,
    #[arg(long)]
    pub serial: u64,
}

#[derive(Debug, Args)]
pub struct BuildArgs {
    #[command(flatten)]
    pub next: NextArgs,
    #[arg(
        long,
        help = "The directory with both halves, instead of building them here"
    )]
    pub parts: Option<PathBuf>,
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "stable",
        value_parser = parse_channel,
        help = "Discord channels whose newest build this release has to support"
    )]
    pub channel: Vec<DiscordChannel>,
    #[arg(
        long,
        help = "What is new, one line for each point, shown once after the update"
    )]
    pub notes: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PartArgs {
    #[arg(value_enum)]
    pub which: Part,
    #[command(flatten)]
    pub next: NextArgs,
    #[arg(long, help = "Directory for this half, cleared first")]
    pub out: PathBuf,
}

#[derive(Debug, Args)]
pub struct TestArgs {
    #[arg(long, help = "The number of this run, for the name of the build")]
    pub run: u64,
}

#[derive(Debug, Args)]
pub struct RunnerSignArgs {
    #[arg(long)]
    pub manifest: PathBuf,
    #[arg(long, conflicts_with_all = ["key", "password_file"], help = "A signature made with one of our keys on another PC")]
    pub given: Option<PathBuf>,
    #[arg(long, required_unless_present = "given")]
    pub key: Option<PathBuf>,
    #[arg(long, required_unless_present = "given")]
    pub password_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PackArgs {
    #[arg(long)]
    pub dist: PathBuf,
    #[arg(long)]
    pub notes: PathBuf,
    #[arg(long, help = "The commit this run is for, anything else is refused")]
    pub commit: String,
    #[arg(long, help = "The number of this run, for the release page")]
    pub run: u64,
    #[arg(
        long,
        help = "The signature of the step for versions from before the packs, needed once"
    )]
    pub step_signature: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct FetchArgs {
    #[arg(help = "The number of the run")]
    pub run: u64,
    #[arg(long, help = "Directory for the files, cleared first")]
    pub out: PathBuf,
    #[arg(
        long,
        help = "A Discord.exe that is not installed here, to check it with these files too"
    )]
    pub discord_exe: Vec<PathBuf>,
}

fn fail(message: impl Into<String>) -> XtaskError {
    XtaskError::Build(message.into())
}

fn read(path: &Path) -> Result<Vec<u8>, XtaskError> {
    fs::read(path).map_err(io_err(path.display().to_string()))
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), XtaskError> {
    fs::write(path, bytes).map_err(io_err(path.display().to_string()))
}

#[must_use]
pub fn only_carries_pins(keys: &KeyChanges, ci: &str, revoked: &[&str]) -> bool {
    keys.add.iter().all(|key| ci != UNSET && key == ci)
        && keys
            .revoke
            .iter()
            .all(|id| revoked.iter().any(|key| KeyId::of(key) == *id))
}

fn next_after(next: &NextArgs) -> Result<Current, XtaskError> {
    let current = current_release(CHANNEL_URL)?;
    if next.serial <= current.serial || next.version <= current.version {
        return Err(fail(format!(
            "{} serial {} has to be higher than the published {} serial {}",
            next.version, next.serial, current.version, current.serial
        )));
    }
    Ok(current)
}

fn keep_tool(dir: &Path) -> Result<(), XtaskError> {
    let tool = std::env::current_exe().map_err(io_err("this program"))?;
    write(&dir.join(TOOL), read(&tool)?)
}

fn build_part(args: &PartArgs) -> Result<(), XtaskError> {
    next_after(&args.next)?;
    let out = std::path::absolute(&args.out).map_err(io_err(args.out.display().to_string()))?;
    part(args.which, &out)?;
    if args.which == Part::Engine {
        keep_tool(&out)?;
    }
    Ok(())
}

fn build(args: &BuildArgs) -> Result<(), XtaskError> {
    let current = next_after(&args.next)?;
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let out = root.join("dist");
    let work = root.join("target/runner-discord");
    reset(&work)?;
    let result = built(args, &current.builds, &work, &out);
    let _ = fs::remove_dir_all(&work);
    result?;
    let manifest = review(&out.join("release").join(MANIFEST))?;
    let commit = built_from(&out, &manifest)?;
    write(&out.join(INSTALL), script_of(&root, &commit)?)?;
    keep_tool(&out)
}

fn built(
    args: &BuildArgs,
    published: &DiscordBuilds,
    work: &Path,
    out: &Path,
) -> Result<(), XtaskError> {
    let mut builds = entries(published);
    let mut exes = Vec::new();
    for &channel in &args.channel {
        let newest = latest(channel)?;
        println!("Discord {} {}", channel.name(), newest.version);
        exes.push(fetch(&newest, &work.join(channel.name()))?);
        let build = (channel, newest.version);
        if !builds.contains(&build) {
            builds.push(build);
        }
    }
    dist_from(
        &DistArgs {
            channel: Channel::Alpha,
            version: args.next.version.clone(),
            serial: args.next.serial,
            downgrade_from: Vec::new(),
            notes: args.notes.clone(),
            add_key: Vec::new(),
            revoke_key: Vec::new(),
            discord_build: builds,
            discord_exe: exes.clone(),
            out: Some(out.to_path_buf()),
        },
        &TrustStore::pinned(),
        args.parts.as_deref(),
    )?;
    let launcher = out.join("files").join(LAUNCHER);
    for exe in &exes {
        let misses = launcher_check(&launcher, exe, &exe.with_extension("launcher.txt"))?;
        if !misses.is_empty() {
            return Err(fail(format!(
                "the built launcher refuses {}: {}",
                exe.display(),
                misses.join(", ")
            )));
        }
    }
    Ok(())
}

fn signer(manifest: &Path, trust: &TrustStore) -> Result<KeyId, XtaskError> {
    let signature = read(&manifest.with_file_name(SIGNATURE))?;
    verify_manifest(
        &read(manifest)?,
        &String::from_utf8_lossy(&signature),
        trust,
    )
    .map(|verified| verified.signer().clone())
    .map_err(|err| XtaskError::NotPinned(err.to_string()))
}

fn tidy(given: &str) -> String {
    format!("{}\n", given.trim().replace("\r\n", "\n"))
}

pub fn take_signature(
    manifest: &Path,
    given: &str,
    ci: &str,
    trust: &TrustStore,
) -> Result<KeyId, XtaskError> {
    let reviewed = review(manifest)?;
    let path = manifest.with_file_name(SIGNATURE);
    write(&path, tidy(given))?;
    let checked = signer(manifest, trust).and_then(|id| {
        if ci != UNSET && id == KeyId::of(ci) && !only_carries_pins(&reviewed.keys, ci, REVOKED) {
            return Err(fail("the CI key never signs changes to the keys"));
        }
        Ok(id)
    });
    if checked.is_err() {
        let _ = fs::remove_file(&path);
    }
    checked
}

fn sign(args: &RunnerSignArgs) -> Result<(), XtaskError> {
    let trust = TrustStore::pinned();
    if let Some(given) = &args.given {
        let text = String::from_utf8_lossy(&read(given)?).into_owned();
        let id = take_signature(&args.manifest, &text, CI, &trust)?;
        println!("The signature is by key {id}");
        return Ok(());
    }
    let (Some(key), Some(password)) = (&args.key, &args.password_file) else {
        return Err(fail("signing needs --key and --password-file"));
    };
    if CI == UNSET {
        return Err(fail("no CI key is pinned in this commit"));
    }
    if !only_carries_pins(&review(&args.manifest)?.keys, CI, REVOKED) {
        return Err(fail("the CI key never signs changes to the keys"));
    }
    sign_command(&SignArgs {
        manifest: args.manifest.clone(),
        key: key.clone(),
        password_file: Some(password.clone()),
    })?;
    if signer(&args.manifest, &trust)? == KeyId::of(CI) {
        return Ok(());
    }
    let _ = fs::remove_file(args.manifest.with_file_name(SIGNATURE));
    Err(fail(
        "this is not the CI key, the main keys never belong on GitHub",
    ))
}

fn packed(args: &PackArgs) -> Result<Bundle, XtaskError> {
    let trust = TrustStore::pinned();
    let release = args.dist.join("release");
    verify_signed(&release.join(MANIFEST), &trust)?;
    let manifest = review(&release.join(MANIFEST))?;
    let commit = built_from(&args.dist, &manifest)?;
    if commit != args.commit {
        return Err(fail(format!(
            "the files are from commit {commit}, this run is for {}",
            args.commit
        )));
    }
    if !args.dist.join(archive_name(&manifest.version)).is_file() {
        return Err(fail("the source archive is missing"));
    }
    step::settle(&args.dist, CiKeys::pinned(), &trust, &mut published_file)?;
    let news = news(&String::from_utf8_lossy(&read(&args.notes)?))?;
    let bundle = bundle(&args.dist, &read(&args.dist.join(INSTALL))?, &trust)?;
    let builds: DiscordBuilds = serde_json::from_slice(&read(&release.join(DISCORD_BUILDS))?)?;
    write(
        &bundle.page,
        page(&bundle, &builds, &commit, Some(args.run), &news),
    )?;
    Ok(bundle)
}

#[must_use]
pub fn first_keys() -> TrustStore {
    TrustStore::from_pins(PRIMARY, BACKUP, UNSET).expect("pinned keys are valid minisign keys")
}

fn made(dist: &Path) -> Result<Vec<Vec<u8>>, XtaskError> {
    [SETUP_NAME, SUMS]
        .into_iter()
        .chain(PACKS)
        .map(|name| read(&dist.join(name)))
        .collect()
}

fn pack(args: &PackArgs) -> Result<(), XtaskError> {
    if let Some(given) = &args.step_signature {
        let text = String::from_utf8_lossy(&read(given)?).into_owned();
        step::write(
            &step::published(&args.dist)?,
            &args.dist,
            CiKeys::pinned(),
            &TrustStore::pinned(),
            |path| {
                let signature = path.with_file_name(SIGNATURE);
                write(&signature, tidy(&text))?;
                Ok(signature)
            },
        )?;
    }
    let bundle = packed(args)?;
    println!("{} {SETUP_NAME}", bundle.setup_hash);
    Ok(())
}

fn publish(args: &PackArgs) -> Result<(), XtaskError> {
    let before = made(&args.dist)?;
    let bundle = packed(args)?;
    if made(&args.dist)? != before {
        return Err(fail("the setup or a pack is not the one that was attested"));
    }
    let previous = args.dist.join("previous");
    reset(&previous)?;
    download_release(CHANNEL_URL, &previous)?;
    let url = serve(&bundle)?;
    let scratch = args.dist.join("check");
    try_updates(
        &bundle,
        &[previous],
        &scratch,
        &url,
        &TrustStore::pinned(),
        &first_keys(),
    )?;
    try_script(&url)?;
    upload(&bundle, Some(&args.commit), repo_name(), &mut run_gh)
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

pub fn commit_of(run: u64, repo: &str, gh: &mut Gh<'_>) -> Result<String, XtaskError> {
    let seen = gh(&owned(&[
        "api",
        &format!("repos/{repo}/actions/runs/{run}"),
        "--jq",
        "[.path, .event, .head_branch, .head_repository.full_name, .head_sha] | join(\" \")",
    ]))?;
    let wanted = format!("{WORKFLOW} workflow_dispatch main {repo} ");
    seen.trim()
        .strip_prefix(&wanted)
        .filter(|sha| sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_owned)
        .ok_or_else(|| {
            fail(format!(
                "run {run} is no release run on main: {}",
                seen.trim()
            ))
        })
}

pub fn attested(file: &Path, commit: &str, repo: &str, gh: &mut Gh<'_>) -> Result<(), XtaskError> {
    gh(&owned(&[
        "attestation",
        "verify",
        &file.display().to_string(),
        "--repo",
        repo,
        "--signer-workflow",
        &format!("{repo}/{WORKFLOW}"),
        "--source-ref",
        "refs/heads/main",
        "--source-digest",
        commit,
        "--deny-self-hosted-runners",
    ]))
    .map(drop)
}

fn names(manifest: &Manifest) -> BTreeSet<&str> {
    manifest
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect()
}

const TEST_NOTE: &str = "\
This is a test build of Plumecord, made from the newest code. It isn't finished and can break.\r\n\
\r\n\
Start  Quit Discord, then open plumecord-test.exe in this folder.\r\n\
Back   Quit Discord and open it as always.\r\n\
\r\n\
Your normal Plumecord and its settings stay as they are. The test build works on a copy of the settings, \
without your saved messages. What you change in it is gone once your normal Plumecord starts again.\r\n\
It doesn't update itself. Delete this folder when you're done.\r\n";

fn build_test(args: &TestArgs) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let commit = clean_commit(&root)?;
    let version = format!("0.0.0-test.{}+{}", args.run, &commit[..7]);
    let out = root.join("dist");
    dist(
        &DistArgs {
            channel: Channel::Alpha,
            version: Version::parse(&version).map_err(|err| fail(err.to_string()))?,
            serial: 1,
            downgrade_from: Vec::new(),
            notes: None,
            add_key: Vec::new(),
            revoke_key: Vec::new(),
            discord_build: Vec::new(),
            discord_exe: Vec::new(),
            out: Some(out.clone()),
        },
        &TrustStore::pinned(),
    )?;
    let manifest = review(&out.join("release").join(MANIFEST))?;
    let size = test_folder(&manifest, &out.join("files"), &out.join("test"))?;
    write(&out.join("setup-size.txt"), size.to_string())
}

pub fn test_folder(manifest: &Manifest, files: &Path, folder: &Path) -> Result<usize, XtaskError> {
    reset(folder)?;
    let mut state = InstallState {
        serial: 0,
        version: manifest.version.clone(),
        channel: manifest.channel,
        trust: TrustStore::default(),
        files: BTreeMap::new(),
    };
    let (mut launcher, mut assets) = (Vec::new(), BTreeMap::new());
    for entry in &manifest.files {
        let name = match entry.path.as_str() {
            LAUNCHER => test_build::LAUNCHER,
            "plumecord.dll" => test_build::LOADER,
            name => name,
        };
        let bytes = read(&files.join(entry.path.as_str()))?;
        let to = folder.join(name);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent.display().to_string()))?;
        }
        write(&to, &bytes)?;
        let path = name.parse().map_err(|err| fail(format!("{name}: {err}")))?;
        state.files.insert(path, entry.sha256.clone());
        if name == test_build::LAUNCHER {
            launcher.clone_from(&bytes);
        }
        assets.insert(asset_name(&entry.path), bytes);
    }
    write(
        &folder.join("state.json"),
        serde_json::to_vec_pretty(&state)?,
    )?;
    write(&folder.join("READ ME.txt"), TEST_NOTE)?;
    Ok(setup::pack(&launcher, &assets).len())
}

fn fetch_run(args: &FetchArgs) -> Result<(), XtaskError> {
    let repo = repo_name();
    let commit = commit_of(args.run, repo, &mut run_gh)?;
    let out = std::path::absolute(&args.out).map_err(io_err(args.out.display().to_string()))?;
    reset(&out)?;
    run_gh(&owned(&[
        "run",
        "download",
        &args.run.to_string(),
        "-R",
        repo,
        "-n",
        ARTIFACT,
        "-D",
        &out.display().to_string(),
    ]))?;
    let release = out.join("release");
    let manifest = review(&release.join(MANIFEST))?;
    if built_from(&out, &manifest)? != commit {
        return Err(fail("the files name another commit than the run"));
    }
    let archive = archive_name(&manifest.version);
    for file in [
        release.join(MANIFEST),
        out.join(&archive),
        out.join(INSTALL),
        out.join(TOOL),
    ] {
        attested(&file, &commit, repo, &mut run_gh)?;
    }
    println!(
        "ok    GitHub built these files from commit {commit}, and all {} have the hash in the manifest",
        manifest.files.len()
    );
    let previous = out.join("previous");
    fs::create_dir_all(&previous).map_err(io_err(previous.display().to_string()))?;
    download_release(CHANNEL_URL, &previous)?;
    let old = read_published(&previous, &TrustStore::pinned())?.manifest;
    for name in names(&manifest).difference(&names(&old)) {
        println!("new   {name}");
    }
    for name in names(&old).difference(&names(&manifest)) {
        println!("gone  {name}");
    }
    let files = out.join("files");
    for entry in &manifest.files {
        let to = entry
            .path
            .as_str()
            .split('/')
            .fold(files.clone(), |full, part| full.join(part));
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent.display().to_string()))?;
        }
        write(&to, read(&release.join(asset_name(&entry.path)))?)?;
    }
    let exes = installed()
        .into_iter()
        .map(|install| install.exe)
        .chain(args.discord_exe.iter().cloned());
    let mut refused = Vec::new();
    for exe in exes {
        let misses = launcher_check(&files.join(LAUNCHER), &exe, &out.join("check.log"))?;
        if misses.is_empty() {
            println!("ok    {}", exe.display());
        } else {
            refused.push(format!("{}: {}", exe.display(), misses.join(", ")));
        }
    }
    if !refused.is_empty() {
        return Err(fail(refused.join("\n")));
    }
    let builds: DiscordBuilds = serde_json::from_slice(&read(&release.join(DISCORD_BUILDS))?)?;
    println!(
        "{}Versions without an ok above were not checked here",
        works_with(&builds)
    );
    println!(
        "Try exactly these files in Discord from {}. Nothing is signed or published yet",
        files.display()
    );
    Ok(())
}

pub fn run(command: &RunnerCmd) -> Result<(), XtaskError> {
    match command {
        RunnerCmd::Part(args) => build_part(args),
        RunnerCmd::Build(args) => build(args),
        RunnerCmd::Sign(args) => sign(args),
        RunnerCmd::Pack(args) => pack(args),
        RunnerCmd::Publish(args) => publish(args),
        RunnerCmd::Fetch(args) => fetch_run(args),
        RunnerCmd::Test(args) => build_test(args),
    }
}
