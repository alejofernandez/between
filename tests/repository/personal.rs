//! US-071: the personal ignore file that Git uses, with Git as the oracle.
//! SR-26, SR-27, SR-33, SR-38, SR-39; T-07, T-11. Every home folder is synthetic.
use super::work::hidden_by_git;
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

/// One new file for each ignore file below, and one that nothing hides.
const NEW: [&str; 6] = [
    "default.new",
    "xdg.new",
    "one.new",
    "two.new",
    "repo.new",
    "never.new",
];
const HOME_CONFIG: &str = ".gitconfig";
const DEFAULT_CONFIG: &str = ".config/git/config";
const XDG_CONFIG: &str = "xdg/git/config";
const NOTICE: &str = "Git may ignore files that this comparison shows: Between does not follow includes in your Git configuration, or variables that replace it.\n";

struct World {
    repo: Folder,
    home: Folder,
}

impl World {
    fn new() -> Self {
        let repo = Folder::new();
        git(&repo.0, &["init", "--quiet", "-b", "main", "--template="]);
        repo.write("tracked.txt", "tracked\n");
        repo.commit("first");
        for name in NEW {
            repo.write(name, "new\n");
        }
        repo.write("repo-rules", "repo.new\n");
        let home = Folder::new();
        home.write(".config/git/ignore", "default.new\n");
        home.write("xdg/git/ignore", "xdg.new\n");
        home.write("one", "one.new\n");
        home.write("with space/two", "two.new\n");
        Self { repo, home }
    }

    fn with(configuration: &[(&str, &str)]) -> Self {
        let world = Self::new();
        for (path, text) in configuration {
            world.home.write(path, world.fill(text));
        }
        world
    }

    fn fill(&self, text: &str) -> String {
        text.replace("HOME", self.home.0.to_str().unwrap())
    }

    /// `between` with this home folder and `variables`.
    fn between(&self, args: &[&str], variables: &[(&str, &str)]) -> Command {
        let mut command = between(&self.repo.0, args);
        command.env("HOME", &self.home.0);
        for (name, value) in variables {
            command.env(name, self.fill(value));
        }
        command
    }

    /// The new files that Between leaves out, and what it says in the terminal.
    fn hidden(&self, variables: &[(&str, &str)]) -> (Vec<String>, String) {
        let viewer = Viewer::open(&mut self.between(&["INDEX", "WORK"], variables));
        let files = viewer.everything().1;
        let hidden = NEW
            .iter()
            .filter(|name| !files.contains_key(&hex(name)))
            .map(|name| (*name).to_owned())
            .collect();
        let mut process = viewer.process;
        process.child.kill().unwrap();
        let said = process.diagnostics.recv_timeout(OUTPUT_TIMEOUT);
        (hidden, said.unwrap().unwrap())
    }

    /// The same from Git, which reads the configuration itself.
    fn hidden_by_git(&self, variables: &[(&str, &str)]) -> Vec<String> {
        let variables: Vec<_> = variables
            .iter()
            .map(|(name, value)| (*name, self.fill(value)))
            .collect();
        let hidden = hidden_by_git(&self.repo.0, &self.home.0, &variables);
        let listed = |name: &&&str| hidden.contains(&(**name).to_owned());
        let listed = NEW.iter().filter(listed);
        listed.map(|name| (*name).to_owned()).collect()
    }

    fn refused(&self, args: &[&str], variables: &[(&str, &str)]) -> String {
        refused(&mut self.between(args, variables))
    }
}

type Case = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static [(&'static str, &'static str)],
    &'static [&'static str],
);

const ONE: &str = "[core]\n\texcludesFile = ~/one\n";
const TWO: &str = "[core]\n\texcludesFile = \"~/with space/two\"\n";
const XDG: (&str, &str) = ("XDG_CONFIG_HOME", "HOME/xdg");

/// The configuration files, the variables, and the new files that Git hides.
const CASES: &[Case] = &[
    ("nothing", &[], &[], &["default.new"]),
    (
        "other settings",
        &[(HOME_CONFIG, "[user]\n\tname = x\n[core]\n\tpager = y\n")],
        &[],
        &["default.new"],
    ),
    ("home", &[(HOME_CONFIG, ONE)], &[], &["one.new"]),
    (
        "default folder",
        &[(DEFAULT_CONFIG, ONE)],
        &[],
        &["one.new"],
    ),
    (
        "both, and the home file is last",
        &[(HOME_CONFIG, ONE), (DEFAULT_CONFIG, TWO)],
        &[],
        &["one.new"],
    ),
    (
        "both, the other way around",
        &[(HOME_CONFIG, TWO), (DEFAULT_CONFIG, ONE)],
        &[],
        &["two.new"],
    ),
    (
        "the home file does not set it",
        &[
            (HOME_CONFIG, "[core]\n\tpager = y\n"),
            (DEFAULT_CONFIG, ONE),
        ],
        &[],
        &["one.new"],
    ),
    ("another folder", &[], &[XDG], &["xdg.new"]),
    (
        "another folder with a value",
        &[(XDG_CONFIG, ONE), (DEFAULT_CONFIG, TWO)],
        &[XDG],
        &["one.new"],
    ),
    (
        "another folder and the home file",
        &[(XDG_CONFIG, ONE), (HOME_CONFIG, TWO)],
        &[XDG],
        &["two.new"],
    ),
    (
        "an empty variable",
        &[(DEFAULT_CONFIG, ONE)],
        &[("XDG_CONFIG_HOME", "")],
        &["one.new"],
    ),
    (
        "another folder that is missing",
        &[(DEFAULT_CONFIG, ONE)],
        &[("XDG_CONFIG_HOME", "HOME/none")],
        &[],
    ),
    (
        "an empty value",
        &[(HOME_CONFIG, "[core]\nexcludesFile =\n")],
        &[],
        &[],
    ),
    (
        "an empty value after another one",
        &[
            (HOME_CONFIG, "[core]\nexcludesFile = \"\"\n"),
            (DEFAULT_CONFIG, ONE),
        ],
        &[],
        &[],
    ),
    (
        "a value after an empty one",
        &[
            (HOME_CONFIG, ONE),
            (DEFAULT_CONFIG, "[core]\nexcludesFile =\n"),
        ],
        &[],
        &["one.new"],
    ),
    (
        "a missing file",
        &[(HOME_CONFIG, "[core]\nexcludesFile = ~/none\n")],
        &[],
        &[],
    ),
    (
        "an absolute path",
        &[(HOME_CONFIG, "[core]\nexcludesFile = HOME/one\n")],
        &[],
        &["one.new"],
    ),
    (
        "two slashes",
        &[(HOME_CONFIG, "[core]\nexcludesFile = ~//one\n")],
        &[],
        &["one.new"],
    ),
    (
        "twice in a file",
        &[(
            HOME_CONFIG,
            "[core]\nexcludesFile = ~/one\nexcludesFile = ~/none\n[core]\nexcludesFile = ~/with space/two\n",
        )],
        &[],
        &["two.new"],
    ),
    (
        "another case",
        &[(HOME_CONFIG, "[CoRe]\nEXCLUDESfile = ~/one\n")],
        &[],
        &["one.new"],
    ),
    (
        "a subsection",
        &[(HOME_CONFIG, "[core \"x\"]\nexcludesFile = ~/one\n")],
        &[],
        &["default.new"],
    ),
    (
        "an empty subsection",
        &[(HOME_CONFIG, "[core \"\"]\nexcludesFile = ~/one\n")],
        &[],
        &["default.new"],
    ),
    (
        "an old subsection",
        &[(HOME_CONFIG, "[core.x]\nexcludesFile = ~/one\n")],
        &[],
        &["default.new"],
    ),
    (
        "another section",
        &[(HOME_CONFIG, "[cores]\nexcludesFile = ~/one\n")],
        &[],
        &["default.new"],
    ),
    (
        "quotes and a comment",
        &[(
            HOME_CONFIG,
            "[core] excludesFile = \"~/with \"space/two ; ~/one\n",
        )],
        &[],
        &["two.new"],
    ),
    (
        "a continued line",
        &[(HOME_CONFIG, "[core]\nexcludesFile = ~/o\\\nne\n")],
        &[],
        &["one.new"],
    ),
    (
        "other line endings",
        &[(HOME_CONFIG, "[core]\r\nexcludesFile = ~/one\r\n")],
        &[],
        &["one.new"],
    ),
    (
        "a byte order mark",
        &[(HOME_CONFIG, "\u{feff}[core]\nexcludesFile = ~/one\n")],
        &[],
        &["one.new"],
    ),
    (
        "a line before every section",
        &[(HOME_CONFIG, "excludesFile = ~/one\n[user]\n")],
        &[],
        &["default.new"],
    ),
    (
        "a commented value",
        &[(HOME_CONFIG, "[core]\n# excludesFile = ~/one\n")],
        &[],
        &["default.new"],
    ),
];

#[test]
fn the_ignore_file_of_git_is_used() {
    for (name, configuration, variables, expected) in CASES {
        let world = World::with(configuration);
        assert_eq!(world.hidden_by_git(variables), *expected, "Git: {name}");
        let (hidden, said) = world.hidden(variables);
        assert_eq!(hidden, *expected, "{name}");
        assert_eq!(said, "", "{name}");
    }
}

// SR-38, SR-39: Git cannot use some of these either. Between never guesses.
#[test]
fn an_unknown_ignore_file_stops_only_working_copy_comparisons() {
    let secret = "synthetic-credential";
    let value = "Between: cannot use core.excludesFile of your Git configuration; it must be an absolute path, start with ~/ or be empty\n";
    let configuration = "Between: cannot find core.excludesFile of Git; your .gitconfig and git/config must be readable files of at most 64 KiB that Git accepts\n";
    let folder = "Between: cannot find core.excludesFile of Git; HOME and XDG_CONFIG_HOME must be absolute paths\n";
    let check = |world: &World, variables: &[(&str, &str)], message: &str| {
        for args in [["HEAD", "WORK"], ["WORK", "INDEX"]] {
            assert_eq!(world.refused(&args, variables), message);
        }
        for args in [["HEAD", "HEAD"], ["HEAD", "INDEX"]] {
            let viewer = Viewer::open(&mut world.between(&args, variables));
            viewer.everything();
        }
    };
    for path in [HOME_CONFIG, DEFAULT_CONFIG] {
        for unknown in ["~user/", "", "%(prefix)/", "./", ":(optional)~/"] {
            let text = format!("[core]\nexcludesFile = {unknown}{secret}\n");
            check(&World::with(&[(path, &text)]), &[], value);
        }
        for malformed in [
            format!("[core\n{secret}"),
            "x".repeat(65 * 1024),
            format!("[core]\nexcludesFile\n[{secret}]\n"),
        ] {
            check(&World::with(&[(path, &malformed)]), &[], configuration);
        }
        let world = World::with(&[(path, ONE)]);
        let file = world.home.0.join(path);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        check(&world, &[], configuration);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        check(&world, &[], configuration);
    }
    // Git would look for these in the repository.
    let world = World::new();
    world.repo.write("inside/git/ignore", "never.new\n");
    world.repo.write(".gitconfig", ONE);
    check(&world, &[("XDG_CONFIG_HOME", "inside")], folder);
    check(&world, &[("HOME", ".")], folder);
    check(&world, &[("HOME", "")], folder);
}

// SR-38: whatever the repository contains, the person who starts Between decides.
#[test]
fn a_repository_cannot_choose_the_ignore_file() {
    let world = World::with(&[(HOME_CONFIG, ONE)]);
    for path in [".gitconfig", ".config/git/config", "git/config"] {
        world
            .repo
            .write(path, "[core]\nexcludesFile = repo-rules\n");
    }
    world.repo.write(".config/git/ignore", "never.new\n");
    assert_eq!(world.hidden(&[]).0, ["one.new"]);
    let rules = world.repo.0.join("repo-rules");
    git(
        &world.repo.0,
        &["config", "core.excludesFile", rules.to_str().unwrap()],
    );
    let text = world.refused(&["INDEX", "WORK"], &[]);
    assert_eq!(text, "Between: unsupported or ambiguous ignore rules\n");
}

// SR-26: an include is not opened. The person is told that Git can differ.
#[test]
fn includes_and_other_configurations_are_said_and_not_followed() {
    let include = "[include]\npath = HOME/included\n";
    let conditional = "[includeIf \"gitdir:/\"]\npath = HOME/included\n";
    for (configuration, variables) in [
        (include, &[] as &[(&str, &str)]),
        (conditional, &[]),
        ("", &[("GIT_CONFIG_GLOBAL", "HOME/included")]),
        (
            "",
            &[
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "core.excludesFile"),
                ("GIT_CONFIG_VALUE_0", "HOME/one"),
            ],
        ),
    ] {
        let world = World::with(&[(HOME_CONFIG, configuration), ("included", ONE)]);
        assert_eq!(world.hidden_by_git(variables), ["one.new"]);
        // A pipe that nobody writes to: reading it would not end.
        let included = world.home.0.join("included");
        fs::remove_file(&included).unwrap();
        assert!(
            output(Command::new("/usr/bin/mkfifo").arg(&included))
                .status
                .success()
        );
        let (hidden, said) = world.hidden(variables);
        assert_eq!(hidden, ["default.new"]);
        assert_eq!(said, NOTICE);
    }
}

// Many people keep their configuration in another folder.
#[test]
fn linked_configurations_are_followed() {
    let world = World::new();
    world.home.write("files/config", ONE);
    symlink("files/config", world.home.0.join(HOME_CONFIG)).unwrap();
    assert_eq!(world.hidden_by_git(&[]), ["one.new"]);
    assert_eq!(world.hidden(&[]).0, ["one.new"]);
}
