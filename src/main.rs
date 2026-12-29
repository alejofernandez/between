mod cli;
use between::transport;

use cli::{Invocation, SessionOptions};
use std::process::ExitCode;

fn main() -> ExitCode {
    let result = match cli::parse(std::env::args_os().skip(1)) {
        Ok(Invocation::Help) => {
            println!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Ok(Invocation::Version) => {
            println!("between {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Invocation::Demo(session)) => {
            let SessionOptions {
                limits,
                open,
                public,
                confirm,
            } = session;
            transport::run_demo(limits, open, public, confirm).map_err(String::from)
        }
        Ok(Invocation::Repository(repository, session)) => {
            let SessionOptions {
                limits,
                open,
                public,
                confirm,
            } = session;
            transport::run_repository(repository, limits, open, public, confirm)
        }
        Err(message) => Err(format!("{message}; use --help.")),
    };
    match result {
        Ok(reason) => {
            eprintln!("Between: {reason}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("Between: {message}");
            ExitCode::FAILURE
        }
    }
}
