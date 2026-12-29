use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_between"))
        .args(args)
        .output()
        .expect("run Between executable")
}

#[test]
fn help_describes_the_available_options() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).expect("UTF-8 help");
    assert!(help.contains("Usage:"));
    assert!(help.contains("--help"));
    assert!(help.contains("--version"));
    assert!(help.contains("local Git repository"));
    assert!(help.contains("open only repositories you trust"));
    assert!(output.stderr.is_empty());
}

#[test]
fn version_matches_package_metadata() {
    let output = run(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 version"),
        format!("between {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn unsupported_argument_is_rejected() {
    let output = run(&["--unsupported"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).expect("UTF-8 diagnostic");
    assert!(error.contains("unsupported arguments"));
    assert!(error.contains("--help"));
}

#[test]
fn extra_argument_is_rejected() {
    let output = run(&["--help", "extra"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("unsupported arguments")
    );
}

#[test]
fn help_describes_demo_and_lifecycle_options() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).expect("UTF-8 help");
    for option in [
        "between [BASE [TARGET]]",
        "INDEX",
        "WORK",
        "between HEAD WORK ",
        "between INDEX WORK ",
        "between HEAD~1 ",
        "between 1a2b3c4~1 1a2b3c4 ",
        "'v1.2^'",
        "--repo PATH",
        "--mode MODE",
        "--allow-git-dir PATH",
        "--allow-common-git-dir PATH",
        "--demo",
        "--open",
        "--public",
        "--confirm",
        "--review",
        "--ticket-ttl",
        "--session-ttl",
        "--idle-timeout",
    ] {
        assert!(help.contains(option), "missing option from help");
    }
    assert!(!help.contains("not available yet"));
}

// Never run --public in a tunnel build: it would open a public tunnel.
#[cfg(not(feature = "tunnel"))]
#[test]
fn public_is_refused_without_the_tunnel_feature() {
    for args in [
        &["--public"][..],
        &["--demo", "--public"],
        &["HEAD", "WORK", "--public"],
    ] {
        let output = run(args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).expect("UTF-8 diagnostic");
        assert!(error.contains("--features tunnel"), "{error}");
    }
}
