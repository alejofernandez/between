//! Complete captures while macOS denies everything outside the repository.
use super::*;
use std::{
    env, io,
    net::{Ipv4Addr, TcpListener, TcpStream},
    process::{Command, Stdio},
};

const TEST: &str =
    "repository::reader::tests::containment::sandbox::captures_need_nothing_outside_the_repository";
const ROOTS: &str = "BETWEEN_SANDBOX_ROOTS";
const OUTSIDE_FILE: &str = "BETWEEN_SANDBOX_OUTSIDE_FILE";
const PORT: &str = "BETWEEN_SANDBOX_PORT";
const PERSONAL: &str = "BETWEEN_SANDBOX_PERSONAL_IGNORE";
const WITH_WORK: &str = "BETWEEN_SANDBOX_WITH_WORK";

/// One attempt at each kind of access that a capture must not need.
fn attempts(outside: &Path, inside: &Path, port: u16) -> Vec<(&'static str, io::Result<()>)> {
    let write = |path: PathBuf| {
        fs::write(&path, b"")?;
        fs::remove_file(path)
    };
    vec![
        ("read outside", fs::read(outside).map(drop)),
        (
            "list outside",
            fs::read_dir(outside.parent().unwrap()).map(drop),
        ),
        (
            "connect",
            TcpStream::connect((Ipv4Addr::LOCALHOST, port)).map(drop),
        ),
        ("execute", Command::new("/usr/bin/true").status().map(drop)),
        ("write outside", write(outside.with_extension("probe"))),
        ("write inside", write(inside.join("probe"))),
    ]
}

/// A comparison that was granted the personal ignore file, whatever its type.
fn granted(
    root: &Path,
    linked: bool,
    (base, target, mode): Endpoints,
    personal: &Path,
) -> Result<SnapshotOwner, ReaderError> {
    let reader = open(root, linked)?.allow_personal_ignore(personal.to_path_buf());
    let cancelled = AtomicBool::new(false);
    SnapshotOwner::new(reader, base.as_bytes(), target.as_bytes(), mode, &cancelled)
}

/// The result of every comparison type with or without `WORK`, as one line each.
fn results(roots: &[PathBuf], personal: &Path, with_work: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for (root, linked) in roots.iter().zip([false, true]) {
        for endpoints in COMPARISONS {
            if [endpoints.0, endpoints.1].contains(&"WORK") != with_work {
                continue;
            }
            let mut owner = granted(root, linked, endpoints, personal).unwrap();
            let mut outcomes = vec![outcome(&owner), load(&owner).unwrap()];
            if outcomes[0].commits.contains(&None) {
                outcomes.push(refresh(&mut owner).unwrap());
            }
            assert!(!outcomes[0].entries[1].is_empty());
            // The personal rule hides one of the two new files.
            for outcome in outcomes.iter().filter(|_| with_work) {
                let lists = |name: &[u8]| outcome.entries[1].iter().any(|item| item.0 == name);
                assert!(lists(b"new.txt") && !lists(b"sub/new.txt"));
            }
            let id = blob_id(format!("{outcomes:?}").as_bytes());
            lines.push(format!("result: linked={linked} {endpoints:?} {id}"));
        }
    }
    lines
}

/// Deny by default. The system libraries and the program itself are readable,
/// because it could not start without them. Opening the repository also opens
/// each directory above it, which allows listing those but not their files.
/// `personal` is one more readable file, without the directories above it.
fn profile(program: &Path, roots: &[PathBuf], personal: Option<&Path>) -> String {
    let quote = |path: &Path| {
        let path = path.to_str().unwrap();
        format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
    };
    let program = quote(program);
    let mut profile = format!(
        "(version 1)\n(deny default)\n(allow sysctl-read)\n\
         (allow process-exec (literal {program}))\n(allow file-read* (literal {program})\n\
         (subpath \"/usr/lib\") (subpath \"/System\") (literal \"/dev/urandom\")"
    );
    for root in roots {
        profile.push_str(&format!("\n(subpath {})", quote(root)));
        for above in root.ancestors().skip(1) {
            profile.push_str(&format!(" (literal {})", quote(above)));
        }
    }
    if let Some(file) = personal {
        profile.push_str(&format!("\n(literal {})", quote(file)));
    }
    profile.push_str(")\n");
    profile
}

/// What runs under the profile. Nothing means anything unless it is active.
fn inside(roots: &[PathBuf]) {
    let path = |name| PathBuf::from(env::var_os(name).unwrap());
    let (outside, personal) = (path(OUTSIDE_FILE), path(PERSONAL));
    let port = env::var(PORT).unwrap().parse().unwrap();
    let with_work = env::var_os(WITH_WORK).is_some();
    for (name, attempt) in attempts(&outside, &roots[0], port) {
        let error = attempt.expect_err(name);
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{name}");
        println!("denied: {name}");
    }
    let denied = |path: &Path| {
        let error = fs::read(path).err().map(|error| error.kind());
        error == Some(io::ErrorKind::PermissionDenied)
    };
    // Exactly this file is readable, and only for the working copy.
    assert!(denied(&personal.with_extension("other")));
    assert_eq!(denied(&personal), !with_work);
    if !with_work {
        // Any attempt to open it fails, as this comparison shows.
        let error = granted(&roots[0], false, WORK, &personal).err();
        assert_eq!(error, Some(ReaderError::PersonalIgnore));
    }
    for line in results(roots, &personal, with_work) {
        println!("{line}");
    }
}

// SR-25, SR-26, SR-29, SR-30, SR-38, T-07, T-08, T-10. Run by scripts/containment.sh.
#[test]
#[ignore = "needs sandbox-exec; run ./scripts/containment.sh"]
fn captures_need_nothing_outside_the_repository() {
    if let Some(roots) = env::var_os(ROOTS) {
        inside(&env::split_paths(&roots).collect::<Vec<_>>());
        return;
    }

    let worlds = [false, true].map(|linked| World::new(INSIDE, linked));
    let roots = worlds.each_ref().map(|world| world.root().to_path_buf());
    let outside = World::new(OUTSIDE, false);
    let file = outside.worktree().join("a.txt");
    let home = Fixture::new();
    fs::create_dir_all(home.0.join(".config/git")).unwrap();
    let personal = home.0.join(".config/git/ignore");
    fs::write(&personal, b"/sub/new.txt\n").unwrap();
    fs::write(personal.with_extension("other"), b"").unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // The same attempts work here, so only the profile can make them fail.
    let mut denied = Vec::new();
    for (name, attempt) in attempts(&file, &roots[0], port) {
        attempt.unwrap_or_else(|error| panic!("{name} failed without a sandbox: {error}"));
        denied.push(format!("denied: {name}"));
    }

    let program = env::current_exe().unwrap().canonicalize().unwrap();
    for with_work in [false, true] {
        let mut expected = denied.clone();
        expected.extend(results(&roots, &personal, with_work));
        let allowed = with_work.then_some(personal.as_path());
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command
            .args(["-p", &profile(&program, &roots, allowed)])
            .arg(&program)
            .args(["--exact", TEST, "--ignored", "--nocapture"])
            .current_dir(&roots[0])
            .env(ROOTS, env::join_paths(&roots).unwrap())
            .env(OUTSIDE_FILE, &file)
            .env(PERSONAL, &personal)
            .env(PORT, port.to_string());
        if with_work {
            command.env(WITH_WORK, "1");
        }
        let actual = run(&mut command);
        assert_eq!(actual, expected);
        for line in actual {
            println!("{line}");
        }
    }
}

/// The reported lines of a child that has to succeed within a minute.
fn run(command: &mut Command) -> Vec<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{}\n{text}\n{errors}",
        output.status
    );
    text.lines()
        .filter(|line| line.starts_with("denied: ") || line.starts_with("result: "))
        .map(str::to_owned)
        .collect()
}
