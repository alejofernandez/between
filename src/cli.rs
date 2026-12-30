use between::session::TimeLimits;
use between::transport::{Mode, NO_TUNNEL, RepositoryOptions};
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

pub const HELP: &str = "\
Between shows the changes of a local Git repository in the browser.

Usage: between [BASE [TARGET]] [OPTIONS]
       between --demo [OPTIONS]

BASE and TARGET are a branch, a tag, a commit ID, HEAD, INDEX for the staged
changes, or WORK for the working copy: the files as they are now, with new files
that Git does not ignore. The defaults are main and HEAD. Opening a repository
requires macOS. Between only reads, but open only repositories you trust.

A commit ID can be shortened to 4 digits or more. After a branch, a tag, a
commit ID or HEAD, ~N goes back N commits along the first parents, and ^N
chooses one of the parents of a merge. Some shells need quotes around a name
with ^, as in 'v1.2^'.

Examples:
  between                     The current branch since it diverged from main
  between HEAD~1              The last commit
  between 1a2b3c4~1 1a2b3c4   One older commit
  between HEAD INDEX          Staged changes
  between HEAD WORK           All changes since the last commit, staged or not
  between INDEX WORK          Changes that are not staged

Repository options, not available with --demo:
  --repo PATH                  Top folder of the worktree (default: current folder)
  --mode MODE                  merge-base: since the endpoints diverged, the default
                               direct: between the endpoints, the default with INDEX
                               or WORK
  --allow-git-dir PATH         Allow the Git directory of a linked worktree
  --allow-common-git-dir PATH  Allow the common Git directory of a linked worktree

Options:
  --demo               Start a synthetic comparison without a repository
  --open               Open the browser instead of printing the launch URL
  --public             Share with one person through a public Cloudflare tunnel
                       (only in a build with the tunnel feature)
  --confirm            With --public: the visitor must also type a code that only
                       this terminal shows
  --review             Let the reviewer comment on lines and send feedback once.
                       Standard output then has only the feedback, and standard
                       error the launch URL. Exit code 3 means no feedback. Not
                       with --demo
  --ticket-ttl TIME    Ticket lifetime (default 60s, with --public or --review 10m,
                       maximum 10m)
  --session-ttl TIME   Absolute session lifetime (default 2h, maximum 24h)
  --idle-timeout TIME  Inactivity timeout (default 15m, with --review none, maximum
                       24h)
  --help               Show this help
  --version            Show the package version

TIME is a positive integer followed by s, m or h.";

pub enum Invocation {
    Help,
    Version,
    Demo(SessionOptions),
    Repository(RepositoryOptions, SessionOptions),
}

pub struct SessionOptions {
    pub open: bool,
    pub public: bool,
    pub confirm: bool,
    pub review: bool,
    pub limits: TimeLimits,
}

const INVALID: &str = "unsupported arguments or invalid option value";
const CONFIRM_ALONE: &str = "--confirm needs --public";
const REVIEW_DEMO: &str = "--review needs a repository and is not available with --demo";
const NO_REPOSITORY: &str = "opening a repository is available only on macOS";

pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Invocation, &'static str> {
    parse_on(args, cfg!(target_os = "macos"), cfg!(feature = "tunnel"))
}

/// `repositories` tells whether this platform may open one, and `tunnel`
/// whether this build can share through a tunnel.
fn parse_on(
    args: impl Iterator<Item = OsString>,
    repositories: bool,
    tunnel: bool,
) -> Result<Invocation, &'static str> {
    let args = args.collect::<Vec<_>>();
    match args.as_slice() {
        [arg] if arg == "--help" => return Ok(Invocation::Help),
        [arg] if arg == "--version" => return Ok(Invocation::Version),
        _ => {}
    }

    let mut args = args.into_iter();
    let mut session = SessionOptions {
        open: false,
        public: false,
        confirm: false,
        review: false,
        limits: TimeLimits::default(),
    };
    let (mut repo, mut mode, mut git_dir, mut common_dir) = (None, None, None, None);
    let mut endpoints = Vec::new();
    let mut seen = Vec::new();
    while let Some(arg) = args.next() {
        if !is_option(&arg) {
            endpoints.push(arg);
            continue;
        }
        if seen.contains(&arg) {
            return Err(INVALID);
        }
        match arg.to_str().ok_or(INVALID)? {
            "--demo" => {}
            "--open" => session.open = true,
            "--public" => session.public = true,
            "--confirm" => session.confirm = true,
            "--review" => session.review = true,
            "--ticket-ttl" => session.limits.ticket = duration(args.next(), 600)?,
            "--session-ttl" => session.limits.absolute = duration(args.next(), 86400)?,
            "--idle-timeout" => session.limits.idle = duration(args.next(), 86400)?,
            "--repo" => repo = Some(path(args.next())?),
            "--allow-git-dir" => git_dir = Some(path(args.next())?),
            "--allow-common-git-dir" => common_dir = Some(path(args.next())?),
            "--mode" => {
                mode = Some(match args.next().as_ref().and_then(|arg| arg.to_str()) {
                    Some("merge-base") => Mode::MergeBase,
                    Some("direct") => Mode::Direct,
                    _ => return Err(INVALID),
                });
            }
            _ => return Err(INVALID),
        }
        seen.push(arg);
    }
    let given = |option: &str| seen.iter().any(|arg| arg == option);
    if session.review {
        if given("--demo") {
            return Err(REVIEW_DEMO);
        }
        // A review waits for a person who reads and writes. One time limit is
        // enough, because the page can warn before it.
        if !given("--ticket-ttl") {
            session.limits.ticket = Duration::from_secs(600);
        }
        if !given("--idle-timeout") {
            session.limits.idle = session.limits.absolute;
        }
    }
    if session.public {
        if !tunnel {
            return Err(NO_TUNNEL);
        }
        // A person who receives a link needs longer than a local browser.
        if !given("--ticket-ttl") {
            session.limits.ticket = Duration::from_secs(600);
        }
    } else if session.confirm {
        return Err(CONFIRM_ALONE);
    }
    if given("--demo") {
        let repository = [
            "--repo",
            "--mode",
            "--allow-git-dir",
            "--allow-common-git-dir",
        ];
        if !endpoints.is_empty() || seen.iter().any(|arg| repository.iter().any(|r| arg == r)) {
            return Err(INVALID);
        }
        return Ok(Invocation::Demo(session));
    }
    if endpoints.len() > 2 {
        return Err(INVALID);
    }
    if !repositories {
        return Err(NO_REPOSITORY);
    }
    let mut endpoints = endpoints.into_iter();
    let options = RepositoryOptions {
        base: endpoints.next().unwrap_or_else(|| "main".into()),
        target: endpoints.next().unwrap_or_else(|| "HEAD".into()),
        repo: repo.unwrap_or_else(|| ".".into()),
        mode,
        git_dir,
        common_dir,
    };
    Ok(Invocation::Repository(options, session))
}

fn is_option(arg: &OsString) -> bool {
    arg.as_encoded_bytes().starts_with(b"-")
}

/// A value like `--open` is more likely a forgotten path than a folder name.
fn path(arg: Option<OsString>) -> Result<PathBuf, &'static str> {
    arg.filter(|arg| !arg.is_empty() && !is_option(arg))
        .map(PathBuf::from)
        .ok_or(INVALID)
}

fn duration(arg: Option<OsString>, max_seconds: u64) -> Result<Duration, &'static str> {
    let text = arg.as_ref().and_then(|arg| arg.to_str()).ok_or(INVALID)?;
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

    fn repository(args: &[OsString]) -> Result<(RepositoryOptions, SessionOptions), &'static str> {
        match parse_on(args.iter().cloned(), true, true)? {
            Invocation::Repository(options, session) => Ok((options, session)),
            _ => panic!("expected a repository"),
        }
    }

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn repository_defaults_and_every_option() {
        let (options, session) = repository(&[]).unwrap();
        assert!(options.base == "main" && options.target == "HEAD");
        assert_eq!(options.repo, PathBuf::from("."));
        assert_eq!(options.mode, None);
        assert!(options.git_dir.is_none() && options.common_dir.is_none());
        assert!(!session.open && session.limits.ticket.as_secs() == 60);

        let (options, _) = repository(&words(&["topic"])).unwrap();
        assert!(options.base == "topic" && options.target == "HEAD");

        let args = [
            "--repo",
            "/r",
            "a",
            "--mode",
            "direct",
            "--open",
            "INDEX",
            "--allow-git-dir",
            "/g",
            "--allow-common-git-dir",
            "/c",
            "--session-ttl",
            "1h",
        ];
        let (options, session) = repository(&words(&args)).unwrap();
        assert!(options.base == "a" && options.target == "INDEX");
        assert_eq!(options.repo, PathBuf::from("/r"));
        assert_eq!(options.mode, Some(Mode::Direct));
        assert_eq!(options.git_dir, Some("/g".into()));
        assert_eq!(options.common_dir, Some("/c".into()));
        assert!(session.open && session.limits.absolute.as_secs() == 3600);
        let (options, _) = repository(&words(&["--mode", "merge-base"])).unwrap();
        assert_eq!(options.mode, Some(Mode::MergeBase));
    }

    // The reader refuses unsupported combinations, such as two of them.
    #[test]
    fn the_working_copy_is_an_endpoint_on_either_side() {
        for [base, target] in [["WORK", "HEAD"], ["HEAD", "WORK"], ["INDEX", "WORK"]] {
            let (options, _) = repository(&words(&[base, target])).unwrap();
            assert!(options.base == base && options.target == target);
            assert_eq!(options.mode, None);
        }
        let (options, _) = repository(&words(&["WORK"])).unwrap();
        assert!(options.base == "WORK" && options.target == "HEAD");
    }

    #[cfg(unix)]
    #[test]
    fn endpoints_and_paths_are_raw_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let raw = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
        let args = [raw(b"\xff"), raw(b"--repo"), raw(b"/\xfe"), raw(b"b\xfd")];
        let (options, _) = repository(&args).unwrap();
        assert!(options.base == raw(b"\xff") && options.target == raw(b"b\xfd"));
        assert_eq!(options.repo, PathBuf::from(raw(b"/\xfe")));
        assert!(repository(&[raw(b"-\xff")]).is_err());
    }

    #[test]
    fn refused_repository_arguments() {
        for args in [
            vec!["a", "b", "c"],
            vec!["--mode"],
            vec!["--mode", "Direct"],
            vec!["--mode", "direct", "--mode", "direct"],
            vec!["--repo"],
            vec!["--repo", ""],
            vec!["--repo", "--open"],
            vec!["--allow-git-dir", "-x"],
            vec!["--allow-common-git-dir"],
            vec!["--"],
            vec!["-"],
            vec!["--help", "main"],
        ] {
            assert_eq!(repository(&words(&args)).err(), Some(INVALID), "{args:?}");
        }
    }

    // US-060: the demo and every repository comparison, in a tunnel build only.
    #[test]
    fn public_needs_a_tunnel_build_and_has_a_longer_ticket() {
        let parse = |args: &[&str], tunnel| parse_on(words(args).into_iter(), true, tunnel);
        for (args, demo, ttl) in [
            (vec!["--public"], false, 600),
            (vec!["--demo", "--public"], true, 600),
            (vec!["--public", "--open", "--demo"], true, 600),
            (vec!["HEAD~1", "--public"], false, 600),
            (vec!["main", "HEAD", "--public", "--repo", "."], false, 600),
            (vec!["HEAD", "INDEX", "--public"], false, 600),
            (vec!["HEAD", "WORK", "--public", "--open"], false, 600),
            (vec!["INDEX", "WORK", "--public"], false, 600),
            (vec!["WORK", "--public"], false, 600),
            (vec!["--demo", "--public", "--ticket-ttl", "60s"], true, 60),
            (vec!["--ticket-ttl", "5s", "--public"], false, 5),
        ] {
            let options = match parse(&args, true) {
                Ok(Invocation::Demo(options)) if demo => options,
                Ok(Invocation::Repository(_, options)) if !demo => options,
                _ => panic!("unexpected result: {args:?}"),
            };
            assert!(options.public);
            assert_eq!(options.limits.ticket.as_secs(), ttl, "{args:?}");
            assert_eq!(options.limits.absolute.as_secs(), 7200);
            assert_eq!(options.limits.idle.as_secs(), 900);
            assert_eq!(parse(&args, false).err(), Some(NO_TUNNEL), "{args:?}");
        }
        for args in [
            vec!["--public", "--public"],
            vec!["--demo", "--public", "--repo", "."],
            vec!["--public", "--lan"],
            vec!["a", "b", "c", "--public"],
        ] {
            assert_eq!(parse(&args, true).err(), Some(INVALID), "{args:?}");
        }
        for args in [vec!["--demo"], vec!["HEAD", "WORK"]] {
            let options = match parse(&args, true) {
                Ok(Invocation::Demo(options) | Invocation::Repository(_, options)) => options,
                _ => panic!("unexpected result: {args:?}"),
            };
            assert!(!options.public && options.limits.ticket.as_secs() == 60);
        }
    }

    // US-061
    #[test]
    fn a_code_is_asked_for_only_with_its_option_and_only_with_public() {
        let parse = |args: &[&str], tunnel| parse_on(words(args).into_iter(), true, tunnel);
        for (args, confirm) in [
            (vec!["--public"], false),
            (vec!["--public", "--confirm"], true),
            (vec!["--confirm", "--open", "HEAD~1", "--public"], true),
            (vec!["--demo", "--confirm", "--public"], true),
        ] {
            let options = match parse(&args, true) {
                Ok(Invocation::Demo(options) | Invocation::Repository(_, options)) => options,
                _ => panic!("unexpected result: {args:?}"),
            };
            assert!(options.public);
            assert_eq!(options.confirm, confirm, "{args:?}");
            assert_eq!(options.limits.ticket.as_secs(), 600);
            assert_eq!(parse(&args, false).err(), Some(NO_TUNNEL), "{args:?}");
        }
        for tunnel in [false, true] {
            for args in [
                vec!["--confirm"],
                vec!["--demo", "--confirm"],
                vec!["HEAD", "WORK", "--confirm", "--open"],
            ] {
                assert_eq!(parse(&args, tunnel).err(), Some(CONFIRM_ALONE), "{args:?}");
            }
        }
        // A code cannot be chosen.
        for args in [
            vec!["--public", "--confirm", "--confirm"],
            vec!["--public", "--confirm=123456"],
        ] {
            assert_eq!(parse(&args, true).err(), Some(INVALID), "{args:?}");
        }
    }

    // US-073, US-074, SR-44: only this option makes a review, with its own defaults.
    #[test]
    fn a_review_is_explicit_and_only_for_a_repository() {
        for (args, ticket, absolute, idle) in [
            (vec!["--review"], 600, 7200, 7200),
            (vec!["HEAD", "WORK", "--review", "--open"], 600, 7200, 7200),
            (vec!["--review", "--session-ttl", "3h"], 600, 10800, 10800),
            (vec!["--idle-timeout", "15m", "--review"], 600, 7200, 900),
            (vec!["--review", "--ticket-ttl", "60s"], 60, 7200, 7200),
        ] {
            let (_, session) = repository(&words(&args)).unwrap();
            assert!(session.review && !session.public, "{args:?}");
            let local = session.limits;
            // The same with `--public`, which needs a build with the tunnel.
            let shared = [&args[..], &["--public"]].concat();
            let (_, session) = repository(&words(&shared)).unwrap();
            assert!(session.review && session.public && !session.confirm);
            for limits in [local, session.limits] {
                let seconds = [limits.ticket, limits.absolute, limits.idle].map(|d| d.as_secs());
                assert_eq!(seconds, [ticket, absolute, idle], "{args:?}");
            }
            let refused = parse_on(words(&shared).into_iter(), true, false);
            assert_eq!(refused.err(), Some(NO_TUNNEL), "{args:?}");
        }
        let (_, session) = repository(&words(&["--public", "--confirm", "--review"])).unwrap();
        assert!(session.review && session.public && session.confirm);
        for args in [vec!["HEAD", "WORK"], vec!["--public"]] {
            let (_, session) = repository(&words(&args)).unwrap();
            assert!(!session.review);
        }
        for (args, message) in [
            (vec!["--demo", "--review"], REVIEW_DEMO),
            (vec!["--demo", "--public", "--review"], REVIEW_DEMO),
            (vec!["--review", "--confirm"], CONFIRM_ALONE),
            (vec!["--review", "--review"], INVALID),
            (vec!["--review=yes"], INVALID),
        ] {
            for tunnel in [false, true] {
                let parsed = parse_on(words(&args).into_iter(), true, tunnel);
                assert_eq!(parsed.err(), Some(message), "{args:?}");
            }
        }
    }

    #[test]
    fn other_platforms_have_only_the_demo() {
        let parse = |args: &[&str]| parse_on(words(args).into_iter(), false, false);
        for args in [
            vec![],
            vec!["main", "HEAD"],
            vec!["HEAD", "WORK"],
            vec!["WORK", "INDEX"],
            vec!["--repo", "."],
            vec!["--open"],
        ] {
            assert_eq!(parse(&args).err(), Some(NO_REPOSITORY));
        }
        assert!(matches!(
            parse(&["--demo", "--open"]),
            Ok(Invocation::Demo(_))
        ));
        assert!(matches!(parse(&["--help"]), Ok(Invocation::Help)));
    }
}
