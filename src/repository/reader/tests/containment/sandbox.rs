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

/// The result of every comparison type, as one line each.
fn results(roots: &[PathBuf]) -> Vec<String> {
    let mut lines = Vec::new();
    for (root, linked) in roots.iter().zip([false, true]) {
        for endpoints in COMPARISONS {
            let mut owner = capture(root, linked, endpoints).unwrap();
            let mut outcomes = vec![outcome(&owner), load(&owner).unwrap()];
            if outcomes[0].commits.contains(&None) {
                outcomes.push(refresh(&mut owner).unwrap());
            }
            assert!(!outcomes[0].entries[1].is_empty());
            let id = blob_id(format!("{outcomes:?}").as_bytes());
            lines.push(format!("result: linked={linked} {endpoints:?} {id}"));
        }
    }
    lines
}

/// Deny by default. The system libraries and the program itself are readable,
/// because it could not start without them. Opening the repository also opens
/// each directory above it, which allows listing those but not their files.
fn profile(program: &Path, roots: &[PathBuf]) -> String {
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
    profile.push_str(")\n");
    profile
}

// SR-25, SR-26, SR-29, SR-30, T-07, T-08, T-10. Run by scripts/containment.sh.
#[test]
#[ignore = "needs sandbox-exec; run ./scripts/containment.sh"]
fn captures_need_nothing_outside_the_repository() {
    if let Some(roots) = env::var_os(ROOTS) {
        let roots: Vec<_> = env::split_paths(&roots).collect();
        let outside = PathBuf::from(env::var_os(OUTSIDE_FILE).unwrap());
        let port = env::var(PORT).unwrap().parse().unwrap();
        // Nothing below means anything unless the profile is active.
        for (name, attempt) in attempts(&outside, &roots[0], port) {
            let error = attempt.expect_err(name);
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{name}");
            println!("denied: {name}");
        }
        for line in results(&roots) {
            println!("{line}");
        }
        return;
    }

    let worlds = [false, true].map(|linked| World::new(INSIDE, linked));
    let roots = worlds.each_ref().map(|world| world.root().to_path_buf());
    let outside = World::new(OUTSIDE, false);
    let file = outside.worktree().join("a.txt");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // The same attempts work here, so only the profile can make them fail.
    let mut expected = Vec::new();
    for (name, attempt) in attempts(&file, &roots[0], port) {
        attempt.unwrap_or_else(|error| panic!("{name} failed without a sandbox: {error}"));
        expected.push(format!("denied: {name}"));
    }
    expected.extend(results(&roots));

    let program = env::current_exe().unwrap().canonicalize().unwrap();
    let mut child = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", &profile(&program, &roots)])
        .arg(&program)
        .args(["--exact", TEST, "--ignored", "--nocapture"])
        .current_dir(&roots[0])
        .env(ROOTS, env::join_paths(&roots).unwrap())
        .env(OUTSIDE_FILE, &file)
        .env(PORT, port.to_string())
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
    let actual: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("denied: ") || line.starts_with("result: "))
        .collect();
    assert_eq!(actual, expected);
    for line in actual {
        println!("{line}");
    }
}
