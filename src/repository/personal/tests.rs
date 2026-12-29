//! SR-26, SR-31, SR-38, SR-39; T-07, T-11. Git itself is the oracle in
//! `tests/repository/personal.rs`.
use super::*;
use crate::repository::tests::{Fixture, containment::bounded};
use crate::repository::unix::race;
use PersonalIgnoreError::{Configuration, RelativeHome, Value};
use std::fs;

const SECRET: &str = "synthetic-credential";

fn environment(home: Option<&str>, config_home: Option<&str>) -> UserEnvironment {
    UserEnvironment {
        home: home.map(Into::into),
        config_home: config_home.map(Into::into),
        overridden: false,
    }
}

/// A home folder whose `.gitconfig` has this content.
fn home(config: impl AsRef<[u8]>) -> (Fixture, UserEnvironment) {
    let home = Fixture::new();
    fs::write(home.0.join(".gitconfig"), config).unwrap();
    let environment = environment(home.0.to_str(), None);
    (home, environment)
}

#[test]
fn only_absolute_folders_are_used() {
    let file = |home, config| find(&environment(home, config)).map(|found| found.file);
    let missing = Fixture::new();
    let missing = missing.0.join("missing").to_str().unwrap().to_owned();
    let below = |rest: &str| Ok(Some(PathBuf::from(format!("{missing}/{rest}"))));
    assert_eq!(file(None, None), Ok(None));
    assert_eq!(file(None, Some("")), Ok(None));
    assert_eq!(file(None, Some(&missing)), below("git/ignore"));
    assert_eq!(file(Some(&missing), None), below(".config/git/ignore"));
    assert_eq!(file(Some(&missing), Some("")), below(".config/git/ignore"));
    for relative in ["", ".", "home", "~", "~/x"] {
        assert_eq!(file(Some(relative), None), Err(RelativeHome));
        assert_eq!(file(Some(relative), Some(&missing)), Err(RelativeHome));
        if !relative.is_empty() {
            assert_eq!(file(Some(&missing), Some(relative)), Err(RelativeHome));
        }
    }
}

#[test]
fn values_that_need_a_guess_are_refused() {
    let resolved = |value: &str, home: Option<&str>| resolve(value.as_bytes(), home.map(Path::new));
    assert_eq!(resolved("", None), Ok(None));
    assert_eq!(resolved("/a b", None), Ok(Some("/a b".into())));
    assert_eq!(resolved("~/a", Some("/h")), Ok(Some("/h/a".into())));
    assert_eq!(
        resolved("~//etc/a", Some("/h")),
        Ok(Some("/h//etc/a".into()))
    );
    for value in [
        "~",
        "~user/a",
        "~user",
        "a",
        "./a",
        "../a",
        "%(prefix)/a",
        ":(optional)~/a",
        " /a",
        "$HOME/a",
    ] {
        assert_eq!(resolved(value, Some("/h")), Err(Value), "{value}");
    }
    assert_eq!(resolved("~/a", None), Err(Value));
}

#[test]
fn a_configuration_that_cannot_be_read_is_an_error_without_its_content() {
    let large = |size: usize| {
        let mut text = format!("[a]\n\tb = {SECRET}\n").into_bytes();
        text.resize(size, b'#');
        text
    };
    let (_home, environment) = home(large(CONFIG_LIMIT));
    assert!(find(&environment).is_ok());
    let text = |rest: &str| format!("[a]\n\tb = {SECRET}\n{rest}").into_bytes();
    for (name, config) in [
        ("too large", large(CONFIG_LIMIT + 1)),
        ("a section", text("[core\n")),
        ("a line", text("!!\n")),
        ("an escape", text("[core]\nexcludesFile = ~/a\\-b\n")),
        ("open quotes", text("[core]\nexcludesFile = \"~/a\n")),
        ("without a value", text("[core]\nexcludesFile\n")),
        ("a zero byte", text("[core]\nexcludesFile = ~/a\0b\n")),
        ("a lone return", text("[core]\rexcludesFile = ~/a\n")),
    ] {
        let (_home, environment) = self::home(config);
        let error = find(&environment).expect_err(name);
        assert_eq!(error, Configuration, "{name}");
        for shown in [error.to_string(), format!("{error:?}")] {
            assert!(!shown.contains(SECRET), "{name}");
        }
        assert!(error.to_string().contains("core.excludesFile"));
    }
    // Every other place of a value that cannot be resolved.
    let (_home, environment) = self::home(format!("[core]\nexcludesFile = ~{SECRET}/a\n"));
    let error = find(&environment).unwrap_err();
    assert_eq!(error, Value);
    assert!(error.to_string().contains("core.excludesFile") && !error.to_string().contains(SECRET));
}

#[test]
fn includes_and_variables_are_reported_and_not_followed() {
    let inner = Fixture::new();
    let other = inner.0.join("other");
    fs::write(&other, "[core]\nexcludesFile = /from/an/include\n").unwrap();
    let path = other.to_str().unwrap();
    for (section, uncertain) in [
        ("include".to_owned(), true),
        ("InClude".to_owned(), true),
        ("includeIf \"gitdir:/\"".to_owned(), true),
        ("included".to_owned(), false),
    ] {
        let (home, environment) = home(format!("[{section}]\npath = {path}\n"));
        let found = find(&environment).unwrap();
        assert_eq!(found.uncertain, uncertain, "{section}");
        assert_eq!(found.file, Some(home.0.join(".config/git/ignore")));
    }
    let (_home, mut environment) = home("[core]\nexcludesFile = /a\n");
    assert!(!find(&environment).unwrap().uncertain);
    environment.overridden = true;
    let found = find(&environment).unwrap();
    assert_eq!((found.file, found.uncertain), (Some("/a".into()), true));
}

// SR-26, SR-29: the same checks as for the ignore file itself.
#[test]
fn a_configuration_that_changes_or_is_no_file_is_an_error() {
    for change in ["edit", "remove", "pipe"] {
        let (home, environment) = home("[core]\nexcludesFile = /a\n");
        let file = home.0.join(".gitconfig");
        let (target, new) = (file.clone(), home.0.join("new"));
        let act = move || match change {
            "edit" => fs::write(&target, "[core]\nexcludesFile = /b\n").unwrap(),
            "remove" => fs::remove_file(&target).unwrap(),
            _ => {
                let made = std::process::Command::new("mkfifo").arg(&new).status();
                assert!(made.unwrap().success());
                fs::rename(&new, &target).unwrap();
            }
        };
        let (name, mut act) = (file.clone(), Some(act));
        let hook = move |_: rustix::fd::BorrowedFd<'_>, reached: &OsStr| {
            if reached == name
                && let Some(act) = act.take()
            {
                act();
            }
        };
        let (result, in_time) = bounded(vec![file], || {
            race::with_race_points(hook, || find(&environment))
        });
        assert!(in_time, "blocked: {change}");
        assert_eq!(result, Err(Configuration), "{change}");
    }
    let (home, environment) = home("");
    fs::remove_file(home.0.join(".gitconfig")).unwrap();
    assert!(find(&environment).is_ok());
    fs::create_dir(home.0.join(".gitconfig")).unwrap();
    assert_eq!(find(&environment), Err(Configuration));
}
