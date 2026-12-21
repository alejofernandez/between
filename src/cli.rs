use between::session::TimeLimits;
use std::ffi::OsString;
use std::time::Duration;

pub const HELP: &str = "Between local demo with a synthetic browser viewer.\n\n\
    Usage: between --demo [OPTIONS]\n\n\
    Options:\n  --demo              Start a synthetic comparison\n  \
    --open              Open the browser explicitly\n  \
    --ticket-ttl TIME    Ticket lifetime (default 60s, maximum 10m)\n  \
    --session-ttl TIME   Absolute session lifetime (default 2h, maximum 24h)\n  \
    --idle-timeout TIME  Inactivity timeout (default 15m, maximum 24h)\n  \
    --help              Show this help\n  \
    --version           Show the package version\n\n\
    TIME is a positive integer followed by s, m or h.";

pub enum Invocation {
    Help,
    Version,
    Demo(DemoOptions),
}

pub struct DemoOptions {
    pub open: bool,
    pub limits: TimeLimits,
}

const INVALID: &str = "unsupported arguments or invalid duration";

pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Invocation, &'static str> {
    let args = args.collect::<Vec<_>>();
    match args.as_slice() {
        [] => return Err("Git comparisons are unavailable; use --demo for the synthetic viewer"),
        [arg] if arg == "--help" => return Ok(Invocation::Help),
        [arg] if arg == "--version" => return Ok(Invocation::Version),
        _ => {}
    }

    let mut args = args.iter();
    let mut options = DemoOptions {
        open: false,
        limits: TimeLimits::default(),
    };
    let mut seen = Vec::new();
    while let Some(arg) = args.next() {
        let flag = arg.to_str().ok_or(INVALID)?;
        if seen.contains(&flag) {
            return Err(INVALID);
        }
        seen.push(flag);
        match flag {
            "--demo" => {}
            "--open" => options.open = true,
            "--ticket-ttl" => options.limits.ticket = duration(args.next(), 600)?,
            "--session-ttl" => options.limits.absolute = duration(args.next(), 86400)?,
            "--idle-timeout" => options.limits.idle = duration(args.next(), 86400)?,
            _ => return Err(INVALID),
        }
    }
    if !seen.contains(&"--demo") {
        return Err(INVALID);
    }
    Ok(Invocation::Demo(options))
}

fn duration(arg: Option<&OsString>, max_seconds: u64) -> Result<Duration, &'static str> {
    let text = arg.and_then(|arg| arg.to_str()).ok_or(INVALID)?;
    let (unit, digits) = text.as_bytes().split_last().ok_or(INVALID)?;
    let multiplier = match unit {
        b's' => 1,
        b'm' => 60,
        b'h' => 3600,
        _ => return Err(INVALID),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(INVALID);
    }
    let seconds = std::str::from_utf8(digits)
        .map_err(|_| INVALID)?
        .parse::<u64>()
        .map_err(|_| INVALID)?
        .checked_mul(multiplier)
        .ok_or(INVALID)?;
    if !(1..=max_seconds).contains(&seconds) {
        return Err(INVALID);
    }
    Ok(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invocation(args: &[&str]) -> Result<Invocation, &'static str> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn demo_options_have_exact_defaults_and_bounds() {
        let Ok(Invocation::Demo(options)) = invocation(&["--demo"]) else {
            panic!("expected demo")
        };
        assert!(!options.open);
        assert_eq!(options.limits.ticket.as_secs(), 60);
        assert_eq!(options.limits.absolute.as_secs(), 7200);
        assert_eq!(options.limits.idle.as_secs(), 900);
        let Ok(Invocation::Demo(options)) = invocation(&[
            "--demo",
            "--open",
            "--ticket-ttl",
            "10m",
            "--session-ttl",
            "24h",
            "--idle-timeout",
            "1s",
        ]) else {
            panic!("expected demo")
        };
        assert!(options.open);
        assert_eq!(options.limits.ticket.as_secs(), 600);
        assert_eq!(options.limits.absolute.as_secs(), 86400);
        assert_eq!(options.limits.idle.as_secs(), 1);
    }

    #[test]
    fn invalid_options_and_durations_never_create_demo() {
        for args in [
            vec!["--open"],
            vec!["--demo", "--repo", "."],
            vec!["--demo", "--demo"],
            vec!["--demo", "--open", "--open"],
            vec!["--demo", "--ticket-ttl"],
            vec!["--demo", "--ticket-ttl", "1s", "--ticket-ttl", "2s"],
            vec!["--demo", "--ticket-ttl", "601s"],
            vec!["--demo", "--session-ttl", "25h"],
            vec!["--demo", "--idle-timeout", "86401s"],
        ] {
            assert!(invocation(&args).is_err());
        }
        for text in [
            "0s",
            "-1s",
            "+1s",
            "1",
            "1.5s",
            "1S",
            "١s",
            "1 s",
            "18446744073709551615h",
            "18446744073709551616s",
        ] {
            assert!(invocation(&["--demo", "--idle-timeout", text]).is_err());
        }
    }
}
