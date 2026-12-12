#![forbid(unsafe_code)]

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
}

pub const fn run(command: &Command) -> Result<(), XtaskError> {
    let name = match command {
        Command::Sunbird(SunbirdCmd::Check) => "sunbird check",
        Command::Sunbird(SunbirdCmd::Audit) => "sunbird audit",
        Command::Keygen(_) => "keygen",
        Command::Manifest(_) => "manifest",
        Command::Sign(_) => "sign",
        Command::Dist(_) => "dist",
    };
    Err(XtaskError::NotImplemented(name))
}
