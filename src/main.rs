use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);

    match (args.next(), args.next()) {
        (Some(arg), None) if arg == "--help" => {
            println!(
                "Between CLI scaffold (viewer is not implemented).\n\n\
                 Usage: between [OPTION]\n\n\
                 Options:\n  --help     Show this help\n  --version  Show the package version"
            );
            ExitCode::SUCCESS
        }
        (Some(arg), None) if arg == "--version" => {
            println!("between {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        (None, None) => {
            eprintln!("Between: viewer is not implemented yet; use --help.");
            ExitCode::FAILURE
        }
        _ => {
            eprintln!("Between: unsupported arguments; use --help.");
            ExitCode::FAILURE
        }
    }
}
