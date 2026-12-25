use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use clap::Args;
use plumecord_update::{
    Channel, Decision, DiscordBuilds, InstallState, Manifest, Sha256Hex, TrustStore, UpdateError,
    apply_key_changes, asset_name, decide, setup, stage, verify_file, verify_manifest,
};
use semver::Version;

use crate::compat::{LAUNCHER, read_published};
use crate::discord::run_bounded;
use crate::dist::{clean_commit, dist, reset};
use crate::gate::{gate, passed_for};
use crate::release::{SETUP_NAME, build_setup, review, sign_command, verify_signed};
use crate::source::{REPOSITORY, archive_name};
use crate::sunbird::{io_err, root};
use crate::{DistArgs, GateArgs, SignArgs, XtaskError};

pub const MANIFEST: &str = "manifest.json";
pub const SIGNATURE: &str = "manifest.json.minisig";
pub const SUMS: &str = "SHA256SUMS.txt";
pub const INSTALL: &str = "install.ps1";
const PAGE: &str = "release-page.md";
const STATE: &str = "state.json";
const TAKE_UPDATE: &str = "--take-update";
const PHOENIX: &str = "https://support.discord.com/hc/en-us/articles/45653406599575-How-to-Try-Discord-Phoenix-with-Nitro-Early-Access";
const TOOLS: [&str; 2] = ["clang-cl", "wasm-opt"];
const CHECK_TIME: Duration = Duration::from_mins(5);
const BATCH: usize = 20;

#[derive(Debug, Args)]
pub struct ReleaseArgs {
    #[arg(
        long,
        help = "What is new in plain words, one line for each point, for the release page"
    )]
    pub notes: PathBuf,
    #[arg(
        long,
        help = "The release directory of the last published version, repeat it to try older ones too"
    )]
    pub previous: Vec<PathBuf>,
    #[arg(
        long,
        conflicts_with = "previous",
        help = "Nothing was published before, so only a fresh install is tried"
    )]
    pub first: bool,
    #[arg(long, required_unless_present = "from")]
    pub version: Option<Version>,
    #[arg(long, required_unless_present = "from")]
    pub serial: Option<u64>,
    #[arg(long, required_unless_present = "from", help = "The secret key file")]
    pub key: Option<PathBuf>,
    #[arg(
        long,
        help = "Read the key password from this file instead of prompting"
    )]
    pub password_file: Option<PathBuf>,
    #[arg(
        long,
        help = "A Discord.exe that is not installed here, to ship what Plumecord locates in it"
    )]
    pub discord_exe: Vec<PathBuf>,
    #[arg(
        long,
        help = "Every test passed for this commit already, outside `xtask gate --full`"
    )]
    pub tested: bool,
    #[arg(
        long,
        conflicts_with_all = ["version", "serial", "key", "password_file", "discord_exe"],
        help = "Use this dist directory, already built and signed, instead of building"
    )]
    pub from: Option<PathBuf>,
    #[arg(
        long,
        help = "Publish on GitHub. Without it everything is made and checked and nothing leaves this PC"
    )]
    pub upload: bool,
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

fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

#[derive(Debug, Clone)]
pub struct Bundle {
    pub manifest: Manifest,
    pub tag: String,
    pub files: Vec<PathBuf>,
    pub setup_hash: String,
    pub page: PathBuf,
}

impl Bundle {
    #[must_use]
    pub fn file(&self, name: &str) -> Option<&PathBuf> {
        self.files.iter().find(|path| name_of(path) == name)
    }
}

pub fn bundle(dist: &Path, script: &[u8], trust: &TrustStore) -> Result<Bundle, XtaskError> {
    let release = dist.join("release");
    let manifest_path = release.join(MANIFEST);
    let manifest = review(&manifest_path)?;
    let setup = dist.join(SETUP_NAME);
    build_setup(&release, &setup, trust)?;
    let packed = read(&setup)?;
    let assets = setup::unpack(&packed).ok_or_else(|| fail("the setup does not open again"))?;
    if assets.len() != manifest.files.len() + 2 {
        return Err(fail("the setup does not hold the whole release"));
    }
    let setup_hash = Sha256Hex::of(&packed).to_string();
    let mut sums = format!("{setup_hash}  {SETUP_NAME}\n");
    let script_path = dist.join(INSTALL);
    write(&script_path, script)?;
    let mut files = vec![setup, script_path];
    let source = dist.join(archive_name(&manifest.version));
    if source.is_file() {
        let _ = writeln!(
            sums,
            "{}  {}",
            Sha256Hex::of(&read(&source)?),
            name_of(&source)
        );
        files.push(source);
    }
    let sums_path = dist.join(SUMS);
    write(&sums_path, sums)?;
    files.push(sums_path);
    files.extend(
        manifest
            .files
            .iter()
            .map(|entry| release.join(asset_name(&entry.path))),
    );
    files.extend([manifest_path, release.join(SIGNATURE)]);
    let mut names: Vec<String> = files.iter().map(|path| name_of(path)).collect();
    names.sort();
    names.dedup();
    if names.len() != files.len() {
        return Err(fail("two files of the release have the same name"));
    }
    Ok(Bundle {
        tag: format!("v{}", manifest.version),
        manifest,
        files,
        setup_hash,
        page: dist.join(PAGE),
    })
}

fn escaped(tag: &str) -> String {
    tag.replace('+', "%2B")
}

fn works_with(builds: &DiscordBuilds) -> String {
    let channels = [
        ("Stable", &builds.stable),
        ("PTB", &builds.ptb),
        ("Canary", &builds.canary),
    ];
    let named: Vec<String> = channels
        .into_iter()
        .filter(|(_, versions)| !versions.is_empty())
        .map(|(channel, versions)| {
            let versions: Vec<String> = versions.iter().map(Version::to_string).collect();
            format!("{channel} {}", versions.join(", "))
        })
        .collect();
    if named.is_empty() {
        String::new()
    } else {
        format!("Works with Discord {}. ", named.join(" and "))
    }
}

#[must_use]
pub fn page(
    bundle: &Bundle,
    builds: &DiscordBuilds,
    commit: Option<&str>,
    news: &[String],
) -> String {
    let link = format!(
        "{REPOSITORY}/releases/download/{}/{SETUP_NAME}",
        escaped(&bundle.tag)
    );
    let archive = archive_name(&bundle.manifest.version);
    let source = if bundle.file(&archive).is_some() {
        format!("`{archive}` is the source code.")
    } else {
        "`SOURCE.txt` says where the source code is.".to_owned()
    };
    let built = commit.map_or_else(String::new, |commit| format!("Built from commit {commit}."));
    let news = news.iter().fold(String::new(), |mut out, line| {
        let _ = writeln!(out, "- {line}");
        out
    });
    format!(
        "### [Download for Windows]({link})\n\
         \n\
         Already using Plumecord? It updates itself, so there's nothing to do.\n\
         \n\
         > [!IMPORTANT]\n\
         > Needs Discord's new app, Phoenix. To check, search for `Phoenix` in Discord's User Settings. If nothing shows up, [Discord hasn't opened it for your account yet]({PHOENIX}).\n\
         \n\
         ## What's new\n\
         \n\
         {news}\
         \n\
         ## Install\n\
         \n\
         1. Download the setup with the link above\n\
         2. Open it. If a blue Windows window says it protected your PC, click **More info**, then **Run anyway**. Windows shows it because the setup has no paid certificate\n\
         3. Read the note in the setup and click **Install**\n\
         \n\
         > [!WARNING]\n\
         > Client mods are against Discord's Terms of Service and can cost you your account.\n\
         \n\
         <details>\n\
         <summary>Check the download</summary>\n\
         \n\
         SHA-256 of `{SETUP_NAME}`\n\
         \n\
         ```\n\
         {}\n\
         ```\n\
         \n\
         Open PowerShell in your Downloads folder and compare it with `(Get-FileHash .\\{SETUP_NAME}).Hash`\n\
         \n\
         </details>\n\
         \n\
         <details>\n\
         <summary>What are the other files?</summary>\n\
         \n\
         You only need `{SETUP_NAME}`. Plumecord loads the others itself when it updates. {source}\n\
         \n\
         {}{built}\n\
         \n\
         </details>\n",
        bundle.setup_hash,
        works_with(builds),
    )
}

pub fn news(text: &str) -> Result<Vec<String>, XtaskError> {
    let lines: Vec<String> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|line| line.trim().trim_start_matches("- ").trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return Err(fail("the notes are empty, write one line for each change"));
    }
    if let Some(line) = lines
        .iter()
        .find(|line| line.contains(['\u{2014}', '\u{2013}']) || line.starts_with('#'))
    {
        return Err(fail(format!(
            "the notes are plain lines without headings and dashes: {line}"
        )));
    }
    Ok(lines)
}

fn answer(stream: &TcpStream, files: &BTreeMap<String, PathBuf>, folders: &[String; 2]) {
    let mut lines = BufReader::new(stream).lines();
    let Some(Ok(asked)) = lines.next() else {
        return;
    };
    while lines
        .next()
        .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
    {}
    let path = asked.split(' ').nth(1).unwrap_or_default();
    let body = folders
        .iter()
        .find_map(|folder| path.strip_prefix(folder.as_str()))
        .and_then(|name| files.get(name))
        .and_then(|path| fs::read(path).ok());
    let status = if body.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let body = body.unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut stream = stream;
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body));
}

pub fn serve(bundle: &Bundle) -> Result<String, XtaskError> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(io_err("the local server"))?;
    let address = listener
        .local_addr()
        .map_err(io_err("the local server"))?
        .to_string();
    let files: BTreeMap<String, PathBuf> = bundle
        .files
        .iter()
        .map(|path| (name_of(path), path.clone()))
        .collect();
    let folders = [
        "/releases/latest/download/".to_owned(),
        format!("/releases/download/{}/", escaped(&bundle.tag)),
    ];
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (files, folders) = (files.clone(), folders.clone());
            std::thread::spawn(move || answer(&stream, &files, &folders));
        }
    });
    Ok(format!("http://{address}/releases"))
}

pub fn fetch(url: &str) -> io::Result<Vec<u8>> {
    let (host, path) = url
        .strip_prefix("http://")
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(|| io::Error::other(format!("{url} is no local address")))?;
    let mut stream = TcpStream::connect(host)?;
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply)?;
    let end = reply
        .windows(4)
        .position(|part| part == b"\r\n\r\n")
        .ok_or_else(|| io::Error::other(format!("{url} gave no answer")))?;
    if !reply.starts_with(b"HTTP/1.1 200 ") {
        return Err(io::Error::new(io::ErrorKind::NotFound, url));
    }
    Ok(reply.split_off(end + 4))
}

fn first_state(trust: &TrustStore) -> InstallState {
    InstallState {
        serial: 0,
        version: Version::new(0, 0, 0),
        channel: Channel::Alpha,
        trust: trust.clone(),
        files: BTreeMap::new(),
    }
}

fn after(manifest: &Manifest, state: &mut InstallState) {
    state.serial = manifest.serial;
    state.version = manifest.version.clone();
    state.files = manifest
        .files
        .iter()
        .map(|entry| (entry.path.clone(), entry.sha256.clone()))
        .collect();
}

fn at(home: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(home.to_path_buf(), |full, part| full.join(part))
}

fn load(home: &Path, trust: &TrustStore) -> Result<InstallState, XtaskError> {
    match fs::read(home.join(STATE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(_) => Ok(first_state(trust)),
    }
}

fn install(release: &Path, home: &Path, trust: &TrustStore) -> Result<Version, XtaskError> {
    let published = read_published(release, trust)?;
    for entry in &published.manifest.files {
        let to = at(home, entry.path.as_str());
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent.display().to_string()))?;
        }
        write(&to, read(&release.join(asset_name(&entry.path)))?)?;
    }
    let mut state = first_state(trust);
    let signature = String::from_utf8_lossy(&read(&release.join(SIGNATURE))?).into_owned();
    verify_manifest(&read(&release.join(MANIFEST))?, &signature, trust)
        .and_then(|verified| apply_key_changes(&verified, &mut state))
        .map_err(|err| fail(err.to_string()))?;
    after(&published.manifest, &mut state);
    write(&home.join(STATE), serde_json::to_vec_pretty(&state)?)?;
    Ok(published.manifest.version)
}

pub fn follow(url: &str, home: &Path, trust: &TrustStore) -> Result<(), XtaskError> {
    let refused = |err: UpdateError| fail(format!("the update is refused: {err}"));
    let get = |name: &str| fetch(&format!("{url}/latest/download/{name}"));
    let state = load(home, trust)?;
    let manifest = get(MANIFEST).map_err(io_err(MANIFEST))?;
    let signature = get(SIGNATURE).map_err(io_err(SIGNATURE))?;
    let signature = String::from_utf8_lossy(&signature);
    let verified = verify_manifest(&manifest, &signature, &state.trust).map_err(refused)?;
    let changed = match decide(&verified, &state).map_err(refused)? {
        Decision::UpToDate => Vec::new(),
        Decision::Update { changed, .. } => changed,
    };
    let staging = home.join("staging");
    let staged = stage(
        &changed,
        &mut |entry| get(&asset_name(&entry.path)),
        &staging,
    )
    .map_err(|err| fail(format!("the update stops: {err}")))?;
    let mut next = state.clone();
    apply_key_changes(&verified, &mut next).map_err(refused)?;
    after(verified.manifest(), &mut next);
    staged
        .commit(home, &home.join(STATE), &next)
        .map_err(|err| fail(format!("the update stops: {err}")))?;
    let _ = fs::remove_dir_all(&staging);
    for path in state.files.keys() {
        if !next.files.contains_key(path) {
            let _ = fs::remove_file(at(home, path.as_str()));
        }
    }
    Ok(())
}

fn knows_take_update(launcher: &Path) -> bool {
    cfg!(windows)
        && fs::read(launcher).is_ok_and(|bytes| {
            bytes
                .windows(TAKE_UPDATE.len())
                .any(|part| part == TAKE_UPDATE.as_bytes())
        })
}

fn ask(launcher: &Path, url: &str, home: &Path) -> Result<String, XtaskError> {
    let (status, output) = run_bounded(
        Command::new(launcher)
            .arg(TAKE_UPDATE)
            .arg(home)
            .env("PLUMECORD_CHANNEL_URL", format!("{url}/latest/download")),
        CHECK_TIME,
        &home.with_extension("log"),
    )?;
    if status.success() {
        Ok(output.trim().to_owned())
    } else {
        Err(fail(format!(
            "{} does not take the update: {}",
            launcher.display(),
            output.trim()
        )))
    }
}

fn whole(home: &Path, manifest: &Manifest, trust: &TrustStore) -> Result<(), XtaskError> {
    let state = load(home, trust)?;
    if state.serial != manifest.serial || state.version != manifest.version {
        return Err(fail(format!(
            "the install says {} serial {} after the update to {} serial {}",
            state.version, state.serial, manifest.version, manifest.serial
        )));
    }
    for entry in &manifest.files {
        verify_file(entry, &read(&at(home, entry.path.as_str()))?)
            .map_err(|err| fail(format!("after the update: {err}")))?;
    }
    Ok(())
}

fn take(
    launcher: &Path,
    url: &str,
    home: &Path,
    manifest: &Manifest,
    trust: &TrustStore,
) -> Result<&'static str, XtaskError> {
    if !knows_take_update(launcher) {
        follow(url, home, trust)?;
        whole(home, manifest, trust)?;
        return Ok("with the update code of this checkout, its launcher has no --take-update yet");
    }
    let first = ask(launcher, url, home)?;
    whole(home, manifest, trust)?;
    let second = ask(launcher, url, home)?;
    if !first.starts_with("Updated") || second != "Current" {
        return Err(fail(format!(
            "{} said {first} and then {second}, not Updated and then Current",
            launcher.display()
        )));
    }
    Ok("with its own launcher")
}

pub fn try_updates(
    bundle: &Bundle,
    previous: &[PathBuf],
    scratch: &Path,
    url: &str,
    trust: &TrustStore,
) -> Result<(), XtaskError> {
    let launcher = bundle
        .file(LAUNCHER)
        .ok_or_else(|| fail(format!("the release has no {LAUNCHER}")))?;
    reset(scratch)?;
    let fresh = scratch.join("fresh");
    fs::create_dir_all(&fresh).map_err(io_err(fresh.display().to_string()))?;
    let how = take(launcher, url, &fresh, &bundle.manifest, trust)?;
    println!("ok    a fresh install takes {}, {how}", bundle.tag);
    for (index, release) in previous.iter().enumerate() {
        let home = scratch.join(format!("previous-{index}"));
        fs::create_dir_all(&home).map_err(io_err(home.display().to_string()))?;
        let version = install(release, &home, trust)?;
        let how = take(&release.join(LAUNCHER), url, &home, &bundle.manifest, trust)?;
        println!("ok    {version} updates to {}, {how}", bundle.tag);
    }
    Ok(())
}

fn try_script(url: &str) -> Result<(), XtaskError> {
    if !cfg!(windows) {
        println!("skip  {INSTALL} only runs on Windows");
        return Ok(());
    }
    let command = format!("irm {url}/latest/download/{INSTALL} | iex");
    for shell in ["powershell", "pwsh"] {
        let output = Command::new(shell)
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
            .arg(&command)
            .env("PLUMECORD_RELEASES", url)
            .env("PLUMECORD_CHECK_ONLY", "1")
            .output();
        let output = match output {
            Err(err) if shell == "pwsh" && err.kind() == io::ErrorKind::NotFound => {
                println!("skip  PowerShell 7 is not installed here");
                continue;
            }
            output => output.map_err(io_err(shell))?,
        };
        if !output.status.success() {
            return Err(fail(format!(
                "{INSTALL} fails in {shell}\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        println!("ok    {INSTALL} accepts the setup in {shell}");
    }
    Ok(())
}

pub type Gh<'a> = dyn FnMut(&[String]) -> Result<String, XtaskError> + 'a;

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

pub fn upload(
    bundle: &Bundle,
    commit: Option<&str>,
    repo: &str,
    gh: &mut Gh<'_>,
) -> Result<(), XtaskError> {
    let tag = bundle.tag.as_str();
    if let Some(commit) = commit {
        gh(&owned(&[
            "api",
            &format!("repos/{repo}/commits/{commit}"),
            "--jq",
            ".sha",
        ]))
        .map_err(|err| fail(format!("{err}\n{commit} is not on GitHub, push it first")))?;
    }
    let listing = gh(&owned(&[
        "release",
        "list",
        "-R",
        repo,
        "--limit",
        "100",
        "--json",
        "tagName,isDraft",
        "--jq",
        ".[] | \"\\(.tagName) \\(.isDraft)\"",
    ]))?;
    let draft = listing.lines().find_map(|line| {
        line.rsplit_once(' ')
            .filter(|(name, _)| *name == tag)
            .map(|(_, draft)| draft == "true")
    });
    let notes = bundle.page.display().to_string();
    match draft {
        Some(false) => {
            return Err(fail(format!(
                "{tag} is already published, and a published version never changes. Use a higher version and serial"
            )));
        }
        Some(true) => println!("Going on with the draft {tag} of an earlier run"),
        None => {
            let mut create = owned(&["release", "create", tag, "-R", repo, "--draft"]);
            create.extend(owned(&["--title", tag, "--notes-file", &notes]));
            if let Some(commit) = commit {
                create.extend(owned(&["--target", commit]));
            }
            gh(&create)?;
        }
    }
    let (rest, last) = bundle.files.split_at(bundle.files.len() - 2);
    for files in rest.chunks(BATCH).chain([last]) {
        let mut send = owned(&["release", "upload", tag, "-R", repo, "--clobber"]);
        send.extend(files.iter().map(|path| path.display().to_string()));
        gh(&send)?;
        println!("Sent {} files", files.len());
    }
    same_on_github(bundle, repo, gh)?;
    gh(&owned(&[
        "release",
        "edit",
        tag,
        "-R",
        repo,
        "--notes-file",
        &notes,
        "--draft=false",
        "--prerelease=false",
        "--latest",
    ]))?;
    let latest = gh(&owned(&[
        "api",
        &format!("repos/{repo}/releases/latest"),
        "--jq",
        ".tag_name",
    ]))?;
    if latest.trim() != tag {
        return Err(fail(format!(
            "{tag} is published, but GitHub calls {} the latest release",
            latest.trim()
        )));
    }
    println!("Published {REPOSITORY}/releases/tag/{}", escaped(tag));
    Ok(())
}

fn same_on_github(bundle: &Bundle, repo: &str, gh: &mut Gh<'_>) -> Result<(), XtaskError> {
    let listing = gh(&owned(&[
        "release",
        "view",
        &bundle.tag,
        "-R",
        repo,
        "--json",
        "assets",
        "--jq",
        ".assets[] | \"\\(.name) \\(.state) \\(.digest)\"",
    ]))?;
    let mut there: Vec<String> = listing.lines().map(str::to_owned).collect();
    let mut here = Vec::with_capacity(bundle.files.len());
    for path in &bundle.files {
        let hash = Sha256Hex::of(&read(path)?);
        here.push(format!("{} uploaded sha256:{hash}", name_of(path)));
    }
    there.sort();
    here.sort();
    let wrong: Vec<&String> = here
        .iter()
        .filter(|line| !there.contains(line))
        .chain(there.iter().filter(|line| !here.contains(line)))
        .collect();
    if wrong.is_empty() {
        println!("All {} files on GitHub are the same as here", here.len());
        return Ok(());
    }
    Err(fail(format!(
        "the draft {} is not the same as the files here, so it stays a draft and nobody gets it. Run it again or delete the draft\n{wrong:#?}",
        bundle.tag
    )))
}

pub fn run_gh(args: &[String]) -> Result<String, XtaskError> {
    let output = Command::new("gh")
        .args(args)
        .output()
        .map_err(io_err("gh"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(fail(format!(
        "gh {} failed: {}",
        args.iter().take(3).cloned().collect::<Vec<_>>().join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

#[must_use]
pub fn repo_name() -> &'static str {
    REPOSITORY.trim_start_matches("https://github.com/")
}

pub fn script_of(root: &Path, commit: &str) -> Result<Vec<u8>, XtaskError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &format!("{commit}:{INSTALL}")])
        .output()
        .map_err(io_err("git"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(fail(format!("{commit} has no {INSTALL}")))
    }
}

pub fn built_from(dist: &Path, manifest: &Manifest) -> Result<String, XtaskError> {
    let path = dist.join("commit.txt");
    let text = String::from_utf8_lossy(&read(&path)?).into_owned();
    let wanted = format!("{} serial {} ", manifest.version, manifest.serial);
    text.trim()
        .strip_prefix(&wanted)
        .map(str::to_owned)
        .ok_or_else(|| {
            fail(format!(
                "{} says {}, the manifest is {wanted}",
                path.display(),
                text.trim()
            ))
        })
}

fn newer(version: &Version, serial: u64, previous: &[PathBuf]) -> Result<(), XtaskError> {
    let trust = TrustStore::pinned();
    for release in previous {
        let old = read_published(release, &trust)?.manifest;
        if serial <= old.serial || *version <= old.version {
            return Err(fail(format!(
                "{version} serial {serial} has to be higher than {} serial {}",
                old.version, old.serial
            )));
        }
    }
    Ok(())
}

fn build(args: &ReleaseArgs, root: &Path) -> Result<PathBuf, XtaskError> {
    let (Some(version), Some(serial), Some(key)) = (&args.version, args.serial, &args.key) else {
        return Err(fail("a build needs --version, --serial and --key"));
    };
    newer(version, serial, &args.previous)?;
    if !key.is_file() {
        return Err(fail(format!("{} is not there", key.display())));
    }
    for tool in TOOLS {
        if Command::new(tool).arg("--version").output().is_err() {
            return Err(fail(format!("{tool} is not on PATH, the build needs it")));
        }
    }
    let commit = clean_commit(root)?;
    if args.tested {
        println!("ok    the tests passed for {commit}, as you say");
    } else if passed_for(root, &commit) {
        println!("ok    the full gate passed for {commit}");
    } else {
        gate(&GateArgs {
            base: "origin/main".to_owned(),
            full: true,
            dry_run: false,
        })?;
    }
    let out = root.join("dist");
    dist(
        &DistArgs {
            channel: Channel::Alpha,
            version: version.clone(),
            serial,
            downgrade_from: Vec::new(),
            add_key: Vec::new(),
            revoke_key: Vec::new(),
            discord_build: Vec::new(),
            discord_exe: args.discord_exe.clone(),
            out: Some(out.clone()),
        },
        &TrustStore::pinned(),
    )?;
    sign_command(&SignArgs {
        manifest: out.join("release").join(MANIFEST),
        key: key.clone(),
        password_file: args.password_file.clone(),
    })?;
    Ok(out)
}

pub fn release(args: &ReleaseArgs) -> Result<(), XtaskError> {
    if args.previous.is_empty() && !args.first {
        return Err(fail(
            "name the last published release with --previous, or say --first when there is none",
        ));
    }
    let news = news(&String::from_utf8_lossy(&read(&args.notes)?))?;
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let trust = TrustStore::pinned();
    let dist = match &args.from {
        Some(dist) => std::path::absolute(dist).map_err(io_err(dist.display().to_string()))?,
        None => build(args, &root)?,
    };
    verify_signed(&dist.join("release").join(MANIFEST), &trust)?;
    let manifest = review(&dist.join("release").join(MANIFEST))?;
    newer(&manifest.version, manifest.serial, &args.previous)?;
    let commit = built_from(&dist, &manifest)?;
    if !dist.join(archive_name(&manifest.version)).is_file() {
        return Err(fail(format!(
            "{} is missing, the licences need the source next to the setup",
            archive_name(&manifest.version)
        )));
    }
    let bundle = bundle(&dist, &script_of(&root, &commit)?, &trust)?;
    let builds: DiscordBuilds = serde_json::from_slice(&read(
        &dist.join("release").join(plumecord_update::DISCORD_BUILDS),
    )?)?;
    write(&bundle.page, page(&bundle, &builds, Some(&commit), &news))?;
    let url = serve(&bundle)?;
    let scratch = dist.join("check");
    try_updates(&bundle, &args.previous, &scratch, &url, &trust)?;
    try_script(&url)?;
    let _ = fs::remove_dir_all(&scratch);
    println!(
        "\n{} from commit {commit}\nRelease page in {}\n",
        bundle.tag,
        bundle.page.display()
    );
    let mut total = 0;
    for path in &bundle.files {
        let size = fs::metadata(path).map_or(0, |meta| meta.len());
        total += size;
        println!("{:>10}  {}", size, name_of(path));
    }
    println!(
        "\n{} files, {} MB. The manifest and its signature go last, and the draft goes live only when GitHub names the same hash for every file",
        bundle.files.len(),
        total >> 20
    );
    if !args.upload {
        println!(
            "Nothing was uploaded. To publish exactly these files, run it again with --from {} --upload",
            dist.display()
        );
        return Ok(());
    }
    upload(&bundle, Some(&commit), repo_name(), &mut run_gh)
}
