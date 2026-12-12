#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::Parser;
use xtask::{Cli, run};

fn main() -> ExitCode {
    match run(&Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
