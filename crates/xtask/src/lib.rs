#![forbid(unsafe_code)]

pub mod audit;
pub mod bench;
pub mod cache;
pub mod commits;
pub mod compat;
pub mod dev;
pub mod discord;
pub mod dist;
pub mod emoji;
pub mod gate;
pub mod import;
pub mod locators;
pub mod module;
pub mod new_module;
pub mod notices;
pub mod patched;
pub mod probe;
pub mod publish;
pub mod reach;
pub mod release;
pub mod series;
pub mod source;
pub mod sunbird;
pub mod tokens;
pub mod tree;
pub mod upstream;
pub mod watch;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use plumecord_discovery::DiscordChannel;
use plumecord_update::Channel;
use semver::Version;

#[derive(Debug, Parser)]
#[command(
    name = "xtask",
    about = "Plumecord build, release and maintenance tasks"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(subcommand, about = "Manage the vendored Sunbird tree")]
    Sunbird(SunbirdCmd),
    #[command(about = "Generate a release signing key pair")]
    Keygen(KeygenArgs),
    #[command(about = "Build a release manifest")]
    Manifest(ManifestArgs),
    #[command(about = "Sign a release manifest")]
    Sign(SignArgs),
    #[command(about = "Assemble release artifacts")]
    Dist(DistArgs),
    #[command(about = "Pack the signed release into Plumecord-Setup.exe")]
    Setup(SetupArgs),
    #[command(
        about = "Test, build, sign and check a release, show what would be uploaded, and publish it with --upload"
    )]
    Release(publish::ReleaseArgs),
    #[command(
        about = "Release support for new Discord builds the published release already handles, without a rebuild"
    )]
    Compat(compat::CompatArgs),
    #[command(about = "Check commit messages against the convention")]
    Commits(CommitsArgs),
    #[command(hide = true, about = "The same as `module new`")]
    NewModule(NewModuleArgs),
    #[command(subcommand, about = "Write, run and check the modules under modules/")]
    Module(ModuleCmd),
    #[command(about = "Measure Plumecord against stock Discord on Windows")]
    Bench(BenchArgs),
    #[command(about = "Print what a Vencord import would change, without changing anything")]
    ImportReport(ImportReportArgs),
    #[command(about = "Regenerate Phoenix's token table from an installed Discord")]
    PhoenixTokens(PhoenixTokensArgs),
    #[command(about = "Regenerate the emoji name table from an installed Discord")]
    EmojiNames(EmojiNamesArgs),
    #[command(about = "Write the probe themes that label every theme area, and print the legend")]
    ThemeProbe(ThemeProbeArgs),
    #[command(about = "Compile a Plumecord theme file and print the Sunbird stylesheet")]
    ThemeCompile(ThemeCompileArgs),
    #[command(
        subcommand,
        about = "Follow Discord's Phoenix builds and release support for new ones"
    )]
    Discord(discord::DiscordCmd),
    #[command(subcommand, about = "Edit a discord-builds.json list")]
    DiscordBuilds(discord::DiscordBuildsCmd),
    #[command(
        subcommand,
        about = "Suggest fixes for locators a new Discord build breaks"
    )]
    Locators(locators::LocatorsCmd),
    #[command(about = "Run the checks the changes since a base revision need, or every check")]
    Gate(GateArgs),
}

#[derive(Debug, Args)]
pub struct GateArgs {
    #[arg(
        long,
        default_value = "origin/main",
        help = "Revision to compare against, the last pushed main by default"
    )]
    pub base: String,
    #[arg(
        long,
        help = "Run every check: Sunbird with release binaries, workspace, modules, Linux and commits"
    )]
    pub full: bool,
    #[arg(long, help = "Print what would run and why, without running it")]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct ThemeProbeArgs {
    #[arg(
        long,
        help = "Directory for probe.theme.css and probe-layout.theme.css"
    )]
    pub out: PathBuf,
}

#[derive(Debug, Args)]
pub struct ThemeCompileArgs {
    #[arg(help = "A .theme.toml file")]
    pub file: PathBuf,
    #[arg(long, help = "A look to merge over the theme")]
    pub look: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct EmojiNamesArgs {
    #[arg(
        long,
        help = "Read this Discord.exe instead of the newest installed Stable"
    )]
    pub exe: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PhoenixTokensArgs {
    #[arg(
        long,
        help = "Read this Discord.exe instead of the newest installed Stable"
    )]
    pub exe: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ImportReportArgs {
    #[arg(
        long,
        help = "Read this settings.json as a Vencord setup instead of searching for installs"
    )]
    pub from: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct BenchArgs {
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..), help = "Stock and injected starts each, alternating")]
    pub runs: u32,
    #[arg(long, default_value_t = 75, value_parser = clap::value_parser!(u64).range(61..), help = "Seconds to wait after the window shows, above Sunbird's 60 second safe-mode threshold")]
    pub settle: u64,
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..), help = "Seconds between the two idle samples")]
    pub idle: u64,
    #[arg(
        long,
        help = "Ask for 30 seconds of scrolling on the last pair and read Discord's jank record"
    )]
    pub scroll: bool,
    #[arg(
        long,
        value_enum,
        default_value = "default",
        help = "Budgets to hold: default, wallpaper (a wallpaper theme on, 41 MB idle memory) or layout (floating panels)"
    )]
    pub profile: bench::Profile,
    #[arg(
        long,
        help = "Directory for report.json, defaults to target/bench in the repository root"
    )]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct NewModuleArgs {
    #[arg(help = "Module id, prefilled from the module map when it names a module there")]
    pub slug: String,
    #[arg(long, help = "Display name, overrides the module map")]
    pub name: Option<String>,
    #[arg(long, help = "Write only module.toml")]
    pub manifest_only: bool,
    #[arg(
        long,
        conflicts_with_all = ["manifest_only", "name"],
        help = "Add the crate to a module that has only its module.toml, keeping it"
    )]
    pub adopt: bool,
}

#[derive(Debug, Args)]
pub struct DevArgs {
    #[arg(help = "Folder of the module under modules/")]
    pub name: String,
    #[arg(
        long,
        num_args = 1..,
        value_name = "TOGGLE",
        help = "Toggles to turn on once the module is loaded"
    )]
    pub on: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum ModuleCmd {
    #[command(about = "Write a module that builds, with a menu row, a setting and scenarios")]
    New(NewModuleArgs),
    #[command(about = "Load a module into the running Discord, again after each change")]
    Dev(DevArgs),
    #[command(about = "Validate every module.toml and check it against the code and the plugins")]
    Check,
    #[command(about = "Run module scenarios, on Windows inside Docker")]
    Test {
        #[arg(help = "Modules or tests to run, all when empty")]
        names: Vec<String>,
    },
    #[command(about = "Check what each module component reaches against its module.toml grants")]
    Reach {
        #[arg(
            long,
            help = "Check these packed plugins instead of building the module crates"
        )]
        dir: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum SunbirdCmd {
    #[command(about = "Check the Sunbird pin and patch series")]
    Check,
    #[command(
        about = "Check out the pin and apply the patch series on branch plumecord, or in a separate tree"
    )]
    Apply {
        #[arg(
            long,
            help = "Create target/tree-<TREE> on branch plumecord-<TREE> instead of using vendor/sunbird"
        )]
        tree: Option<String>,
    },
    #[command(
        about = "Export commits on branch plumecord, or a tree's commits, as the patch series"
    )]
    Export {
        #[arg(
            long,
            help = "Export this tree: fixups keep their numbers, new commits take the next free ones"
        )]
        tree: Option<String>,
    },
    #[command(about = "Remove a tree with its branch and target directory")]
    Drop {
        #[arg(long)]
        tree: String,
        #[arg(
            long,
            help = "Drop it even when it holds commits that are not exported"
        )]
        force: bool,
    },
    #[command(about = "Audit the vendored tree for removed code paths")]
    Audit,
    #[command(about = "Run the patched tree's tests and dependency checks")]
    Test {
        #[arg(
            long,
            help = "Test this tree's checkout as it is, in its own target directory"
        )]
        tree: Option<String>,
    },
    #[command(
        about = "Run the shipped Sunbird plugins' own scenarios on the harness (Linux or macOS)"
    )]
    PluginsTest {
        #[arg(help = "Plugins to run, the allow-listed ones when empty")]
        names: Vec<String>,
    },
    #[command(
        about = "List upstream Sunbird commits since the last review, locator and Discord build fixes first"
    )]
    Upstream {
        #[arg(
            long = "try",
            num_args = 1..,
            value_name = "SHA",
            help = "Cherry-pick these commits in order onto the patch series in a throwaway tree and report which apply"
        )]
        picks: Vec<String>,
        #[arg(
            long,
            value_name = "REV",
            conflicts_with = "picks",
            help = "Record REV as reviewed in vendor/sunbird.reviewed, so the next listing starts after it"
        )]
        reviewed: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct CommitsArgs {
    #[arg(long, help = "Git revision range, for example origin/main..HEAD")]
    pub range: String,
}

#[derive(Debug, Args)]
pub struct KeygenArgs {
    #[arg(long, help = "Directory outside the repository for the key files")]
    pub out: PathBuf,
    #[arg(
        long,
        help = "Write only the revocable CI signing key, ci.key and ci.pub"
    )]
    pub ci: bool,
}

#[derive(Debug, Args)]
pub struct ManifestArgs {
    #[arg(long)]
    pub dist: PathBuf,
    #[arg(long, value_parser = parse_channel)]
    pub channel: Channel,
    #[arg(long)]
    pub version: Version,
    #[arg(long)]
    pub serial: u64,
    #[arg(long)]
    pub downgrade_from: Vec<Version>,
    #[arg(long, help = "Public key file to add to the trusted set")]
    pub add_key: Vec<PathBuf>,
    #[arg(long, help = "Public key file to revoke from the trusted set")]
    pub revoke_key: Vec<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SignArgs {
    #[arg(long)]
    pub manifest: PathBuf,
    #[arg(long, help = "Path to the password protected secret key file")]
    pub key: PathBuf,
    #[arg(
        long,
        help = "Read the key password from this file instead of prompting"
    )]
    pub password_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    #[arg(
        long,
        help = "The dist directory holding a signed release/, default dist"
    )]
    pub dist: Option<PathBuf>,
}

fn parse_channel(value: &str) -> Result<Channel, String> {
    match value {
        "alpha" => Ok(Channel::Alpha),
        "beta" => Ok(Channel::Beta),
        "stable" => Ok(Channel::Stable),
        _ => Err("expected alpha, beta or stable".to_owned()),
    }
}

fn parse_discord_build(value: &str) -> Result<(DiscordChannel, Version), String> {
    let (channel, version) = value
        .split_once('=')
        .ok_or("expected <channel>=<version>, like stable=2.0.101652")?;
    let channel = [
        DiscordChannel::Stable,
        DiscordChannel::Ptb,
        DiscordChannel::Canary,
    ]
    .into_iter()
    .find(|known| known.name() == channel)
    .ok_or("expected stable, ptb or canary")?;
    Ok((channel, version.parse().map_err(|err| format!("{err}"))?))
}

#[derive(Debug, Args)]
pub struct DistArgs {
    #[arg(long, value_parser = parse_channel)]
    pub channel: Channel,
    #[arg(long)]
    pub version: Version,
    #[arg(long)]
    pub serial: u64,
    #[arg(long)]
    pub downgrade_from: Vec<Version>,
    #[arg(long, help = "Public key file to add to the trusted set")]
    pub add_key: Vec<PathBuf>,
    #[arg(long, help = "Public key file to revoke from the trusted set")]
    pub revoke_key: Vec<PathBuf>,
    #[arg(
        long,
        value_parser = parse_discord_build,
        value_name = "CHANNEL=VERSION",
        help = "A Discord build this release was checked against elsewhere, added to the installed builds the built launcher accepts"
    )]
    pub discord_build: Vec<(DiscordChannel, Version)>,
    #[arg(
        long,
        help = "A Discord.exe that is not installed here, to ship what Plumecord locates in it"
    )]
    pub discord_exe: Vec<PathBuf>,
    #[arg(
        long,
        help = "Output directory, defaults to dist in the repository root"
    )]
    pub out: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum XtaskError {
    #[error("{context}: {source}")]
    Io {
        context: String,
        source: std::io::Error,
    },
    #[error("{0} must contain exactly one 40 character lowercase hex commit id")]
    InvalidPin(String),
    #[error("the committed sunbird submodule pointer is {head} but the pin is {pin}")]
    PinMismatch { head: String, pin: String },
    #[error(
        "applying the patch series stopped\n{0}\nresolve it, run `git -C vendor/sunbird am --continue`, then `cargo xtask sunbird export`"
    )]
    AmInProgress(String),
    #[error("git {args} failed\n{output}")]
    Git { args: String, output: String },
    #[error("refusing to use {0}: it is inside the repository, keep secret keys outside it")]
    InsideRepo(String),
    #[error("refusing to overwrite {0}")]
    WouldOverwrite(String),
    #[error("key passwords must not be empty")]
    EmptyPassword,
    #[error("the passwords do not match")]
    PasswordMismatch,
    #[error("dist contains a path the update format refuses: {0}")]
    UnsafePath(String),
    #[error("dist contains paths that differ only by case: {0}")]
    DuplicatePath(String),
    #[error("signature check against the pinned keys failed: {0}")]
    NotPinned(String),
    #[error("unusable public key {0}")]
    BadKey(String),
    #[error("minisign: {0}")]
    Minisign(#[from] minisign::PError),
    #[error("the audit cannot scan {0}: it is missing")]
    AuditDirMissing(String),
    #[error("the sunbird tree contains {0} forbidden markers")]
    Audit(usize),
    #[error("the patch series touches the module sdk: {0}")]
    SdkPatched(String),
    #[error(
        "the patch series touches the themes crate, which builds from the pinned checkout: {0}"
    )]
    ThemesPatched(String),
    #[error(
        "vendor/sunbird/crates/themes is neither the pinned nor the patched themes crate, and it is compiled into the release: {0}"
    )]
    ThemesDrift(String),
    #[error("{0} commit messages break the convention")]
    Commits(usize),
    #[error(
        "no release keys are pinned in crates/plumecord-update/src/pinned.rs, make them with `cargo xtask keygen` first"
    )]
    Unpinned,
    #[error("{0}")]
    Modules(String),
    #[error("the licence notices are incomplete\n{0}")]
    Notices(String),
    #[error("module `{module}` is intercept-only, but {file} uses `{token}`")]
    ModuleSends {
        module: String,
        file: String,
        token: &'static str,
    },
    #[error("{0}")]
    Build(String),
    #[error("{0}")]
    Tree(String),
    #[error(
        "refusing to export, patches changed by another task since this tree was created\n{0}\ncreate a new tree from the current series, cherry-pick this tree's commits there and export that"
    )]
    TreeConflict(String),
    #[error("{0}")]
    Bench(String),
    #[error("{0}")]
    Upstream(String),
    #[error("{0}")]
    Tokens(String),
    #[error("{0}")]
    Discord(String),
    #[error("{0}")]
    WorkToDo(String),
    #[error("manifest encoding: {0}")]
    Json(#[from] serde_json::Error),
}

impl XtaskError {
    #[must_use]
    pub const fn code(&self) -> u8 {
        match self {
            Self::WorkToDo(_) => 2,
            _ => 1,
        }
    }
}

pub fn run(command: &Command) -> Result<(), XtaskError> {
    match command {
        Command::Sunbird(SunbirdCmd::Check) => sunbird::check(),
        Command::Sunbird(SunbirdCmd::Apply { tree: None }) => sunbird::apply(),
        Command::Sunbird(SunbirdCmd::Apply { tree: Some(name) }) => tree::apply(name),
        Command::Sunbird(SunbirdCmd::Export { tree: None }) => sunbird::export(),
        Command::Sunbird(SunbirdCmd::Export { tree: Some(name) }) => tree::export(name),
        Command::Sunbird(SunbirdCmd::Drop { tree, force }) => tree::remove(tree, *force),
        Command::Sunbird(SunbirdCmd::Audit) => audit::run(),
        Command::Sunbird(SunbirdCmd::Test { tree: None }) => patched::test(),
        Command::Sunbird(SunbirdCmd::Test { tree: Some(name) }) => tree::test(name),
        Command::Sunbird(SunbirdCmd::PluginsTest { names }) => patched::plugins_test(names),
        Command::Sunbird(SunbirdCmd::Upstream { picks, reviewed }) => {
            upstream::run(picks, reviewed.as_deref())
        }
        Command::Keygen(args) => release::keygen_command(args),
        Command::Manifest(args) => release::manifest_command(args),
        Command::Sign(args) => release::sign_command(args),
        Command::Dist(args) => dist::dist(args, &plumecord_update::TrustStore::pinned()),
        Command::Setup(args) => release::setup_command(args),
        Command::Release(args) => publish::release(args),
        Command::Compat(args) => compat::compat_command(args),
        Command::Commits(args) => commits::run(&args.range),
        Command::NewModule(args) | Command::Module(ModuleCmd::New(args)) => new_module::run(args),
        Command::Module(ModuleCmd::Dev(args)) => dev::run(args),
        Command::Module(ModuleCmd::Check) => module::check(),
        Command::Module(ModuleCmd::Test { names }) => module::test(names),
        Command::Module(ModuleCmd::Reach { dir }) => module::reach(dir.as_deref()),
        Command::Bench(args) => bench::run(args),
        Command::ImportReport(args) => import::report(args.from.as_deref()),
        Command::PhoenixTokens(args) => tokens::generate(args.exe.as_deref()),
        Command::EmojiNames(args) => emoji::generate(args.exe.as_deref()),
        Command::ThemeProbe(args) => probe::theme_probe(&args.out),
        Command::ThemeCompile(args) => probe::theme_compile(&args.file, args.look.as_deref()),
        Command::Discord(command) => discord::run(command),
        Command::DiscordBuilds(command) => discord::run_builds(command),
        Command::Locators(locators::LocatorsCmd::Suggest(args)) => locators::suggest(args),
        Command::Gate(args) => gate::gate(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_the_tree_and_gate_commands() {
        let cli = Cli::try_parse_from(["xtask", "sunbird", "apply", "--tree", "ui"]).unwrap();
        assert!(
            matches!(cli.command, Command::Sunbird(SunbirdCmd::Apply { tree: Some(name) }) if name == "ui")
        );
        let cli = Cli::try_parse_from(["xtask", "sunbird", "export"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Sunbird(SunbirdCmd::Export { tree: None })
        ));
        let cli =
            Cli::try_parse_from(["xtask", "sunbird", "drop", "--tree", "ui", "--force"]).unwrap();
        assert!(
            matches!(cli.command, Command::Sunbird(SunbirdCmd::Drop { tree, force: true }) if tree == "ui")
        );
        assert!(Cli::try_parse_from(["xtask", "sunbird", "drop"]).is_err());
        let cli =
            Cli::try_parse_from(["xtask", "sunbird", "upstream", "--try", "a1", "b2"]).unwrap();
        assert!(
            matches!(cli.command, Command::Sunbird(SunbirdCmd::Upstream { picks, reviewed: None }) if picks == ["a1", "b2"])
        );
        assert!(
            Cli::try_parse_from([
                "xtask",
                "sunbird",
                "upstream",
                "--try",
                "a",
                "--reviewed",
                "b"
            ])
            .is_err()
        );
        let cli = Cli::try_parse_from(["xtask", "gate"]).unwrap();
        assert!(
            matches!(cli.command, Command::Gate(GateArgs { base, full: false, dry_run: false }) if base == "origin/main")
        );
        let cli = Cli::try_parse_from(["xtask", "gate", "--full", "--base", "HEAD~3"]).unwrap();
        assert!(
            matches!(cli.command, Command::Gate(GateArgs { base, full: true, .. }) if base == "HEAD~3")
        );
    }

    #[test]
    fn parses_the_module_commands() {
        let cli = Cli::try_parse_from(["xtask", "new-module", "demo", "--manifest-only"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::NewModule(NewModuleArgs { slug, name: None, manifest_only: true, adopt: false }) if slug == "demo"
        ));
        let cli = Cli::try_parse_from(["xtask", "new-module", "demo", "--adopt"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::NewModule(NewModuleArgs {
                manifest_only: false,
                adopt: true,
                ..
            })
        ));
        assert!(
            Cli::try_parse_from(["xtask", "new-module", "demo", "--adopt", "--manifest-only"])
                .is_err()
        );
        let cli = Cli::try_parse_from(["xtask", "module", "new", "demo"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Module(ModuleCmd::New(NewModuleArgs { slug, .. })) if slug == "demo"
        ));
        let cli = Cli::try_parse_from(["xtask", "module", "dev", "demo", "--on", "Demo"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Module(ModuleCmd::Dev(DevArgs { name, on })) if name == "demo" && on == ["Demo"]
        ));
        let cli = Cli::try_parse_from(["xtask", "module", "test", "a", "b"]).unwrap();
        assert!(
            matches!(cli.command, Command::Module(ModuleCmd::Test { names }) if names == ["a", "b"])
        );
        let cli = Cli::try_parse_from(["xtask", "module", "check"]).unwrap();
        assert!(matches!(cli.command, Command::Module(ModuleCmd::Check)));
        let cli = Cli::try_parse_from(["xtask", "module", "reach", "--dir", "plugins"]).unwrap();
        assert!(
            matches!(cli.command, Command::Module(ModuleCmd::Reach { dir: Some(dir) }) if dir == std::path::Path::new("plugins"))
        );
    }

    #[test]
    fn bench_defaults_and_refuses_a_short_settle() {
        let cli = Cli::try_parse_from(["xtask", "bench", "--scroll"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Bench(BenchArgs {
                runs: 5,
                settle: 75,
                idle: 30,
                scroll: true,
                profile: bench::Profile::Default,
                out: None
            })
        ));
        let cli = Cli::try_parse_from(["xtask", "bench", "--profile", "wallpaper"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Bench(BenchArgs {
                profile: bench::Profile::Wallpaper,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["xtask", "bench", "--profile", "fancy"]).is_err());
        assert!(Cli::try_parse_from(["xtask", "bench", "--settle", "60"]).is_err());
        assert!(Cli::try_parse_from(["xtask", "bench", "--runs", "0"]).is_err());
    }
}
