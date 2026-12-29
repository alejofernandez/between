mod cli;
use between::transport::{self, Ended};

use cli::{Invocation, SessionOptions};
use std::process::ExitCode;

/// A review that ended without feedback. It is neither success nor an error.
const NO_FEEDBACK: u8 = 3;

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
                review: _,
            } = session;
            transport::run_demo(limits, open, public, confirm)
                .map(Ended::Reading)
                .map_err(String::from)
        }
        Ok(Invocation::Repository(repository, session)) => {
            let SessionOptions {
                limits,
                open,
                public,
                confirm,
                review,
            } = session;
            transport::run_repository(repository, limits, open, public, confirm, review)
        }
        Err(message) => Err(format!("{message}; use --help.")),
    };
    match result {
        Ok(Ended::Reading(reason)) => {
            eprintln!("Between: {reason}");
            ExitCode::SUCCESS
        }
        Ok(Ended::Feedback) => {
            eprintln!("Between: feedback received");
            ExitCode::SUCCESS
        }
        Ok(Ended::NoFeedback(reason)) => {
            eprintln!("Between: {reason}; no feedback");
            ExitCode::from(NO_FEEDBACK)
        }
        Err(message) => {
            eprintln!("Between: {message}");
            ExitCode::FAILURE
        }
    }
}
