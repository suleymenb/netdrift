//! netdrift — Network Config Drift & Compliance Checker.
//!
//! * `netdrift check`          fetch, sanitize, validate and diff
//! * `netdrift update-golden`  store the fetched configs as the new baseline
//! * `netdrift gui` (default)  desktop dashboard on top of the same engine

mod cli;
mod compliance;
mod diff;
mod engine;
mod error;
mod gui;
mod hostkey;
mod http;
mod import;
mod inventory;
mod logins;
mod mock;
mod phase;
mod report;
mod secrets;
mod ssh;
#[cfg(test)]
mod ssh_lab;
mod store;
#[cfg(test)]
mod testserver;
mod vendor;
#[cfg(test)]
mod vendor_tests;
mod workspace;

use std::process::ExitCode;

use clap::Parser;
use colored::Colorize;

use crate::cli::{Cli, Command};

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.no_color || std::env::var_os("NO_COLOR").is_some() {
        colored::control::set_override(false);
    }

    // No subcommand (or `gui`, or `--screenshot`) opens the dashboard.
    if cli.screenshot.is_some() || matches!(cli.command, None | Some(Command::Gui)) {
        let options = gui::GuiOptions {
            inventory: cli.inventory,
            compliance: cli.compliance,
            screenshot: cli.screenshot,
        };
        return match gui::run(options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{} {e:#}", "error:".red().bold());
                ExitCode::from(1)
            }
        };
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!(
                "{} could not start the async runtime: {e}",
                "error:".red().bold()
            );
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(cli::run(cli)) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{} {e:#}", "error:".red().bold());
            ExitCode::from(1)
        }
    }
}
