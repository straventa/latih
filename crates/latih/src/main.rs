//! The `latih` command. Every output says that no money moves.

mod check;
mod client;
mod explain;
mod init;
mod project;
mod providers;
mod server;
mod up;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    version,
    about = "Practise Indonesian payments without a bank account. TEST - NOT A PAYMENT. \
             Unofficial, not related to ASPI or any bank."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make test keys, a secret and latih.toml in this folder
    Init,
    /// Test how your app handles payment callbacks, including wrong ones
    #[command(after_long_help = check::HELP)]
    Check(check::Args),
    /// Say why a request's signature is wrong
    #[command(after_long_help = explain::HELP)]
    Explain(Box<explain::Args>),
    /// Act as the payment provider on this computer
    #[command(after_long_help = up::HELP)]
    Up(up::Args),
    /// List the unofficial provider profiles of `--provider`
    Providers,
}

#[tokio::main]
async fn main() -> ExitCode {
    let done = match Cli::parse().command {
        Command::Init => init::run().map(|()| 0),
        Command::Check(args) => check::run(args).await,
        Command::Explain(args) => explain::run(*args),
        Command::Up(args) => up::run(args).await.map(|()| 0),
        Command::Providers => {
            print!("{}", providers::list());
            Ok(0)
        }
    };
    match done {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("latih: {message}");
            ExitCode::from(2)
        }
    }
}
