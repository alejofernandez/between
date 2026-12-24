mod cli;
use between::transport;

use cli::Invocation;
use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::parse(std::env::args_os().skip(1)) {
        Ok(Invocation::Help) => {
            println!("{}", cli::HELP);
            ExitCode::SUCCESS
        }
        Ok(Invocation::Version) => {
            println!("between {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Invocation::Demo(options)) => match transport::run_demo(options.limits, options.open) {
            Ok(reason) => {
                eprintln!("Between: {reason}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("Between: {message}");
                ExitCode::FAILURE
            }
        },
        Err(message) => {
            eprintln!("Between: {message}; use --help.");
            ExitCode::FAILURE
        }
    }
}
