#![forbid(unsafe_code)]

pub mod sunbird;

use clap::{Args, Parser, Subcommand};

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
}

#[derive(Debug, Subcommand)]
pub enum SunbirdCmd {
    #[command(about = "Check the Sunbird pin and patch series")]
    Check,
    #[command(about = "Check out the pin and apply the patch series on branch plumecord")]
    Apply,
    #[command(about = "Export commits on branch plumecord as the patch series")]
    Export,
    #[command(about = "Audit the vendored tree for removed code paths")]
    Audit,
}

#[derive(Debug, Args)]
pub struct KeygenArgs {}

#[derive(Debug, Args)]
pub struct ManifestArgs {}

#[derive(Debug, Args)]
pub struct SignArgs {}

#[derive(Debug, Args)]
pub struct DistArgs {}

#[derive(Debug, thiserror::Error)]
pub enum XtaskError {
    #[error("{0} is not implemented yet")]
    NotImplemented(&'static str),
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
}

pub fn run(command: &Command) -> Result<(), XtaskError> {
    let name = match command {
        Command::Sunbird(SunbirdCmd::Check) => return sunbird::check(),
        Command::Sunbird(SunbirdCmd::Apply) => return sunbird::apply(),
        Command::Sunbird(SunbirdCmd::Export) => return sunbird::export(),
        Command::Sunbird(SunbirdCmd::Audit) => "sunbird audit",
        Command::Keygen(_) => "keygen",
        Command::Manifest(_) => "manifest",
        Command::Sign(_) => "sign",
        Command::Dist(_) => "dist",
    };
    Err(XtaskError::NotImplemented(name))
}
