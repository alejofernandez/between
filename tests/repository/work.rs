//! US-034: working copy changes, compared with what Git reports for the same
//! files. SR-05, SR-08 to SR-14, SR-25 to SR-32, SR-38, SR-39; T-06 to T-08, T-11.
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

const PERSONAL: &str = ".config/git/ignore";
const PERSONAL_ERROR: &str = "Between: the personal ignore file of Git cannot be used; it is core.excludesFile of your Git configuration, or else git/ignore in ~/.config, and must be a readable file of at most 64 KiB with simple patterns\n";

/// `between` with this home folder. No test may use the real one.
fn work(folder: &Path, home: &Path, args: &[impl AsRef<OsStr>]) -> Command {
    let mut command = between(folder, args);
    command.env("HOME", home);
    command
}

fn home(rules: &str) -> Folder {
    let home = Folder::new();
    home.write(PERSONAL, rules);
    home
}

/// Git with the same personal ignore file, and a copy of the index.
fn git_reads(folder: &Path, home: &Path, index: &Path, args: &[&str]) -> Vec<u8> {
    let output = output(
        Command::new("git")
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(folder)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_INDEX_FILE", index),
    );
    assert!(output.status.success(), "git {args:?} failed");
    output.stdout
}

/// The new files that Git hides. It finds the personal ignore file itself.
pub(super) fn hidden_by_git(
    folder: &Path,
    home: &Path,
    variables: &[(&str, String)],
) -> Vec<String> {
    let mut command = Command::new("git");
    command
        .args(["ls-files", "--others", "--ignored", "--exclude-standard"])
        .current_dir(folder)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for (name, value) in variables {
        command.env(name, value);
    }
    let output = output(&mut command);
    assert!(output.status.success(), "Git refused the configuration");
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// One path that differs. Lines are absent for binary files, links and types.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    old: Option<String>,
    new: Option<String>,
    lines: Option<(usize, usize)>,
}
type Changes = BTreeMap<String, Change>;

/// Index entries made by `git add -N`.
fn marked(folder: &Path, home: &Path, index: &Path) -> Vec<String> {
    // Each name ends with NUL and is followed by five lines about its entry.
    let listing = git_reads(folder, home, index, &["ls-files", "--debug", "-z"]);
    let listing = String::from_utf8(listing).unwrap();
    let mut parts = listing.split('\0');
    let mut path = parts.next().unwrap();
    let mut marked = Vec::new();
    for part in parts {
        let mut lines = part.splitn(6, '\n');
        let flags = lines.nth(4).unwrap().rsplit_once("flags: ").unwrap().1;
        if u32::from_str_radix(flags, 16).unwrap() & 0x2000_0000 != 0 {
            marked.push(path.to_owned());
        }
        path = lines.next().unwrap();
    }
    marked
}

/// `git diff` plus the files that `git ls-files --others --exclude-standard`
/// lists. Those are added to a copy of the index by name only, so that Git also
/// counts their lines. A `--cached` comparison is Git's alone.
fn expected_from_git(folder: &Path, home: &Path, base: &[&str], reverse: bool) -> Changes {
    let scratch = Folder::new();
    let index = scratch.0.join("index");
    let original = git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    );
    fs::copy(original.trim_end(), &index).unwrap();
    let others = git_reads(
        folder,
        home,
        &index,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    );
    let others = String::from_utf8(others).unwrap();
    let others: Vec<_> = others.split_terminator('\0').collect();
    let staged = base.first() == Some(&"--cached");
    // Taken before untracked files are marked in the copy as well.
    let marked = marked(folder, home, &index);
    if !staged && !others.is_empty() {
        let args = [&["add", "--intent-to-add", "--"], others.as_slice()].concat();
        git_reads(folder, home, &index, &args);
    }
    let diff = |format| {
        let mut args = vec!["diff", "--no-renames", "--no-ext-diff", "-z", format];
        args.extend(reverse.then_some("-R"));
        args.extend(base);
        String::from_utf8(git_reads(folder, home, &index, &args)).unwrap()
    };
    let mode = |text: &str| (text != "000000").then(|| text.to_owned());
    let mut changes = Changes::new();
    let raw = diff("--raw");
    let mut fields = raw.split_terminator('\0');
    while let Some(entry) = fields.next() {
        let modes: Vec<_> = entry[1..].split(' ').take(2).collect();
        let change = Change {
            old: mode(modes[0]),
            new: mode(modes[1]),
            lines: None,
        };
        changes.insert(hex(fields.next().unwrap()), change);
    }
    for entry in diff("--numstat").split_terminator('\0') {
        let fields: Vec<_> = entry.splitn(3, '\t').collect();
        let change = changes.get_mut(&hex(fields[2])).unwrap();
        let regular = |mode: &Option<String>| mode.as_ref().is_none_or(|m| m.starts_with("100"));
        if regular(&change.old) && regular(&change.new) {
            let count = |text: &str| text.parse::<usize>().ok();
            change.lines = count(fields[0]).zip(count(fields[1]));
        }
    }
    // The one deliberate difference: Git lists a marked file that no longer
    // exists as a deleted empty file. Nothing was staged, so Between does not.
    if base.is_empty() {
        for path in marked {
            let gone = fs::symlink_metadata(folder.join(&path)).map_or(true, |m| m.is_dir());
            if gone {
                let change = changes.remove(&hex(&path)).expect("Git lists it");
                let present = if reverse { change.new } else { change.old };
                assert!(present.is_some() && matches!(change.lines, None | Some((0, 0))));
            }
        }
    }
    changes
}

/// Added and deleted lines on all pages, after opening a closed file.
fn lines(viewer: &Viewer, file: &Value) -> Option<(usize, usize)> {
    let id = file["id"].as_str().unwrap();
    let open = !file["closed"].is_null();
    let mut count = (0, 0);
    let mut received = 0;
    loop {
        let detail = viewer.detail(id, open, received);
        match detail["kind"].as_str().unwrap() {
            "text" => (),
            "metadata" | "binary" | "symlink" | "gitlink" => return None,
            _ => panic!("unexpected detail {detail}"),
        }
        for hunk in detail["hunks"].as_array().unwrap() {
            for row in hunk["rows"].as_array().unwrap() {
                received += 1;
                match row["kind"].as_str().unwrap() {
                    "addition" => count.0 += 1,
                    "deletion" => count.1 += 1,
                    _ => (),
                }
            }
        }
        if detail["total"] == received {
            return Some(count);
        }
    }
}

/// Every change shown by Between equals Git's. An exact rename is one entry
/// here, and a deleted and an added file for Git.
fn assert_equal_to_git(viewer: &Viewer, mut git: Changes, context: &str) -> usize {
    let total = git.len();
    let text = |value: &Value| value.as_str().map(str::to_owned);
    for (file, _) in viewer.everything().1.values() {
        let (old, new) = (text(&file["oldPath"]), text(&file["newPath"]));
        let (old_mode, new_mode) = (text(&file["oldMode"]), text(&file["newMode"]));
        if file["change"] == "renamed" {
            let old = git.remove(&old.unwrap()).expect(context);
            let new = git.remove(&new.unwrap()).expect(context);
            assert_eq!((old.old, old.new), (old_mode, None), "{context}");
            assert_eq!((new.old, new.new), (None, new_mode), "{context}");
            let swapped = new.lines.map(|(added, deleted)| (deleted, added));
            assert_eq!(old.lines, swapped, "{context}");
            continue;
        }
        let path = new.or(old).unwrap();
        // Only the mode differs. Git counts no lines, or calls the file binary.
        if file["change"] == "mode-changed" {
            let change = git.remove(&path).expect(context);
            assert_eq!((change.old, change.new), (old_mode, new_mode), "{context}");
            assert!(matches!(change.lines, None | Some((0, 0))), "{context}");
            continue;
        }
        let actual = Change {
            old: old_mode,
            new: new_mode,
            lines: lines(viewer, file),
        };
        assert_eq!(Some(actual), git.remove(&path), "{context}: {file}");
    }
    assert!(git.is_empty(), "{context}: not shown: {git:?}");
    total
}

/// `HEAD INDEX`, `INDEX WORK` and `HEAD WORK`, in both directions.
fn matches_git(folder: &Path, home: &Path, grants: &[&str], context: &str) -> usize {
    let mut total = 0;
    for (from, to, base) in [
        ("HEAD", "INDEX", vec!["--cached", "HEAD"]),
        ("HEAD", "WORK", vec!["HEAD"]),
        ("INDEX", "WORK", vec![]),
    ] {
        for reverse in [false, true] {
            let endpoints = if reverse { [to, from] } else { [from, to] };
            let args = [&endpoints, grants].concat();
            let viewer = Viewer::open(&mut work(folder, home, &args));
            let context = format!("{context}: {endpoints:?}");
            let expected = expected_from_git(folder, home, &base, reverse);
            total += assert_equal_to_git(&viewer, expected, &context);
        }
    }
    total
}

/// Every kind of change named in the acceptance criteria.
fn changed_repository() -> Folder {
    let folder = Folder::new();
    git(&folder.0, &["init", "--quiet", "-b", "main", "--template="]);
    for name in [
        "staged.txt",
        "unstaged.txt",
        "both.txt",
        "deleted.txt",
        "deleted-staged.txt",
        "untracked-again.txt",
        "old name.txt",
        "old staged.txt",
        "script.sh",
        "becomes-link",
        "folder/same.txt",
    ] {
        folder.write(name, format!("{name}\n{}", numbered(12)));
    }
    folder.write("tracked.log", "tracked\n");
    folder.write("image.bin", b"\0old");
    folder.write("Cargo.lock", "version = 1\n");
    symlink("staged.txt", folder.0.join("link")).unwrap();
    folder.commit("first");
    folder.write(".gitignore", "*.log\nbuild/\n");

    folder.write("staged.txt", "staged\n");
    folder.write("both.txt", "staged\n");
    git(&folder.0, &["add", "staged.txt", "both.txt"]);
    folder.write("both.txt", "staged\nand not staged\n");
    folder.write("unstaged.txt", numbered(14));
    fs::remove_file(folder.0.join("deleted.txt")).unwrap();
    git(&folder.0, &["rm", "--quiet", "deleted-staged.txt"]);
    git(
        &folder.0,
        &["rm", "--quiet", "--cached", "untracked-again.txt"],
    );
    folder.write("untracked-again.txt", "new content\n");
    git(&folder.0, &["mv", "old staged.txt", "new staged.txt"]);
    let name = |name| folder.0.join(name);
    fs::rename(name("old name.txt"), name("new name.txt")).unwrap();
    fs::set_permissions(name("script.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(name("becomes-link")).unwrap();
    symlink("folder", name("becomes-link")).unwrap();
    fs::remove_file(name("link")).unwrap();
    symlink("/outside/the/repository", name("link")).unwrap();
    symlink("missing", name("new-link")).unwrap();
    folder.write("tracked.log", "tracked, and changed\n");
    folder.write("image.bin", b"\0new!");
    folder.write("new.bin", b"\0new");
    folder.write("Cargo.lock", "version = 2\n");
    folder.write("folder/new.txt", "new\nwithout a line ending");
    folder.write("folder/empty.txt", "");
    folder.write("long.txt", numbered(5000));
    folder.write("large.txt", numbered(60_000));
    folder.write("ignored.log", "ignored\n");
    folder.write("build/output.txt", "ignored\n");
    folder
}

#[test]
fn every_kind_of_change_matches_git() {
    let repo = changed_repository();
    let home = home("*.private\n");
    repo.write("notes.private", "hidden by the personal file\n");
    matches_git(&repo.0, &home.0, &[], "all kinds");

    let viewer = Viewer::open(&mut work(&repo.0, &home.0, &["HEAD", "WORK"]));
    let (text, files) = viewer.everything();
    assert_eq!(text, format!("{}: HEAD → working copy", name(&repo)));
    assert_eq!(
        changes(&files),
        expected(&[
            (".gitignore", "added"),
            ("Cargo.lock", "modified"),
            ("becomes-link", "type-changed"),
            ("both.txt", "modified"),
            ("deleted-staged.txt", "deleted"),
            ("deleted.txt", "deleted"),
            ("folder/empty.txt", "added"),
            ("folder/new.txt", "added"),
            ("image.bin", "modified"),
            ("large.txt", "added"),
            ("link", "modified"),
            ("long.txt", "added"),
            ("new name.txt", "renamed"),
            ("new staged.txt", "renamed"),
            ("new-link", "added"),
            ("new.bin", "added"),
            ("script.sh", "mode-changed"),
            ("staged.txt", "modified"),
            ("tracked.log", "modified"),
            ("unstaged.txt", "modified"),
            ("untracked-again.txt", "modified"),
        ])
    );
    // SR-28: links are shown as data and never followed.
    let link = &files[&hex("link")].1;
    assert_eq!(link["new"], hex("/outside/the/repository"));
    // Files that are rarely read stay closed, and binary ones are summarized.
    for (path, reason) in [("Cargo.lock", "lockfile"), ("large.txt", "large")] {
        let (file, detail) = &files[&hex(path)];
        assert_eq!(
            (&file["closed"], &detail["kind"]),
            (&json!(reason), &json!("closed"))
        );
    }
    assert_eq!(files[&hex("image.bin")].1["kind"], "binary");

    let (text, files) = Viewer::open(&mut work(&repo.0, &home.0, &["INDEX", "WORK"])).everything();
    assert_eq!(
        text,
        format!("{}: staged changes → working copy", name(&repo))
    );
    let both = files[&hex("both.txt")].1.to_string();
    assert!(both.contains("\"and not staged\"") && !files.contains_key(&hex("staged.txt")));
    let (text, _) = Viewer::open(&mut work(&repo.0, &home.0, &["WORK"])).everything();
    assert_eq!(text, format!("{}: working copy → HEAD", name(&repo)));
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    fn content(&mut self) -> String {
        let prefix = if self.below(8) == 0 { "\0" } else { "" };
        let count = self.below(12);
        let lines: Vec<_> = (0..count)
            .map(|_| format!("{}\n", self.pick(&["a", "b", "c", "", "d d"])))
            .collect();
        let end = self.pick(&["", "", "no line ending"]);
        format!("{prefix}{}{end}", lines.concat())
    }

    fn path(&mut self) -> String {
        let folder = self.pick(&["", "", "one/", "one/two/", "out/", "two words/"]);
        let name = self.pick(&["a", "b", "c", "keep", "[x]", "é"]);
        let ending = self.pick(&["", ".txt", ".log", ".tmp"]);
        format!("{folder}{name}{ending}")
    }

    fn rules(&mut self) -> String {
        const RULES: [&str; 14] = [
            "*.log",
            "*.tmp",
            "!*.log",
            "!keep*",
            "out/",
            "/a",
            "two",
            "one/two/*",
            "**/b.txt",
            "!b.txt",
            "\\[x]*",
            "# comment",
            "!out/",
            "c.*  ",
        ];
        let count = self.below(5);
        let rules: Vec<_> = (0..count)
            .map(|_| format!("{}\n", self.pick(&RULES)))
            .collect();
        rules.concat()
    }
}

/// Write, replace, delete or change the mode of random files.
fn disturb(random: &mut Random, repo: &Folder, count: usize) {
    for _ in 0..count {
        let path = repo.0.join(random.path());
        // A file can be in the way of a folder, and the other way around.
        if path.is_dir() || fs::create_dir_all(path.parent().unwrap()).is_err() {
            continue;
        }
        let exists = path.symlink_metadata().is_ok();
        match random.below(8) {
            0 | 1 if exists => fs::remove_file(&path).unwrap(),
            2 if exists && !path.is_symlink() => {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            3 => {
                let _ = fs::remove_file(&path);
                symlink(random.pick(&["a", "missing", "../out"]), &path).unwrap();
            }
            _ => {
                let _ = fs::remove_file(&path);
                fs::write(&path, random.content()).unwrap();
            }
        }
    }
}

/// Reproduce one failure with the seed in its message.
#[test]
fn random_changes_match_git() {
    let (mut total, mut marks, mut gone) = (0, 0, 0);
    for seed in 0..12 {
        let mut random = Random(seed);
        let (repo, home) = (Folder::new(), home(&random.rules()));
        git(&repo.0, &["init", "--quiet", "-b", "main", "--template="]);
        fs::create_dir(repo.0.join(".git/info")).unwrap();
        disturb(&mut random, &repo, 30);
        repo.write("always.txt", "always\n");
        repo.commit("first");
        repo.write(".git/info/exclude", random.rules());
        repo.write(".gitignore", random.rules());
        disturb(&mut random, &repo, 12);
        git(&repo.0, &["add", "--all"]);
        for _ in 0..3 {
            let tracked = git(&repo.0, &["ls-files", "-z"]);
            let tracked: Vec<_> = tracked.split_terminator('\0').collect();
            let args = ["rm", "--quiet", "--cached", "--", random.pick(&tracked)];
            git(&repo.0, &args);
        }
        disturb(&mut random, &repo, 15);
        // Mark some of the new files, ignored ones too, then change them again.
        for ignored in [&[] as &[&str], &["--ignored"]] {
            let list = ["ls-files", "--others", "--exclude-standard", "-z"];
            let others = git(&repo.0, &[&list, ignored].concat());
            let chosen: Vec<_> = others
                .split_terminator('\0')
                .filter(|_| random.below(2) == 0)
                .collect();
            if !chosen.is_empty() {
                let add = ["--literal-pathspecs", "add", "-N", "-f", "--"];
                git(&repo.0, &[&add, chosen.as_slice()].concat());
                marks += chosen.len();
                // Rarely hit by chance: a marked file that no longer exists.
                if random.below(3) == 0 {
                    fs::remove_file(repo.0.join(random.pick(&chosen))).unwrap();
                }
            }
        }
        disturb(&mut random, &repo, 10);
        if random.below(2) == 0 && repo.0.join("one").is_dir() {
            repo.write("one/.gitignore", random.rules());
        }
        total += matches_git(&repo.0, &home.0, &[], &format!("seed {seed}"));
        let status = git(&repo.0, &["ls-files", "--deleted", "-z"]);
        let index = repo.0.join(".git/index");
        gone += marked(&repo.0, &home.0, &index)
            .iter()
            .filter(|path| status.split_terminator('\0').any(|p| p == *path))
            .count();
    }
    assert!(
        marks > 40 && gone > 0,
        "marked {marks}, of which {gone} gone"
    );
    assert!(total > 400, "only {total} changes were compared");
}

// US-035: `git add -N` stages no content.
#[test]
fn marked_files_match_git() {
    let repo = Folder::new();
    git(&repo.0, &["init", "--quiet", "-b", "main", "--template="]);
    repo.write("again.txt", "committed\n");
    repo.write("moved.txt", numbered(12));
    repo.write(".gitignore", "*.log\n");
    repo.commit("first");
    let home = Folder::new();
    repo.write("text.txt", "one\ntwo\n");
    repo.write("empty.txt", "");
    repo.write("image.bin", b"\0new");
    repo.write("script.sh", "#!/bin/sh\n");
    let executable = fs::Permissions::from_mode(0o755);
    fs::set_permissions(repo.0.join("script.sh"), executable).unwrap();
    symlink("missing", repo.0.join("link")).unwrap();
    repo.write("kept.log", "ignored, but marked\n");
    repo.write("folder/new.txt", "new\n");
    git(&repo.0, &["rm", "--quiet", "--cached", "again.txt"]);
    repo.write("again.txt", "committed\nand changed\n");
    fs::rename(repo.0.join("moved.txt"), repo.0.join("renamed.txt")).unwrap();
    let new = [
        "again.txt",
        "empty.txt",
        "folder/new.txt",
        "image.bin",
        "kept.log",
        "link",
        "renamed.txt",
        "script.sh",
        "text.txt",
    ];
    git(
        &repo.0,
        &[&["add", "-N", "-f", "--"], new.as_slice()].concat(),
    );
    matches_git(&repo.0, &home.0, &[], "marked");

    let shown = |viewer: &Viewer| changes(&viewer.everything().1);
    let open = |args: [&str; 2]| Viewer::open(&mut work(&repo.0, &home.0, &args));
    let added: Vec<_> = new
        .iter()
        .filter(|path| !matches!(**path, "again.txt" | "renamed.txt"))
        .map(|path| (*path, "added"))
        .collect();
    let mut unstaged = added.clone();
    unstaged.extend([("again.txt", "added"), ("renamed.txt", "renamed")]);
    assert_eq!(shown(&open(["INDEX", "WORK"])), expected(&unstaged));
    let mut all = added;
    all.extend([("again.txt", "modified"), ("renamed.txt", "renamed")]);
    assert_eq!(shown(&open(["HEAD", "WORK"])), expected(&all));

    let mut staged = open(["HEAD", "INDEX"]);
    assert_eq!(shown(&staged), expected(&[("again.txt", "deleted")]));
    git(&repo.0, &["add", "text.txt"]);
    assert_eq!(staged.refresh(), "refreshed");
    assert_eq!(
        shown(&staged),
        expected(&[("again.txt", "deleted"), ("text.txt", "added")])
    );
    matches_git(&repo.0, &home.0, &[], "one staged");
}

// US-035, a deliberate difference from Git.
#[test]
fn a_marked_file_that_no_longer_exists_is_not_shown() {
    let repo = Folder::new();
    git(&repo.0, &["init", "--quiet", "-b", "main", "--template="]);
    repo.write("again.txt", "committed\n");
    repo.commit("first");
    let home = Folder::new();
    git(&repo.0, &["rm", "--quiet", "--cached", "again.txt"]);
    repo.write("gone.txt", "never staged\n");
    repo.write("empty.txt", "");
    git(
        &repo.0,
        &["add", "-N", "again.txt", "gone.txt", "empty.txt"],
    );
    for path in ["again.txt", "gone.txt", "empty.txt"] {
        fs::remove_file(repo.0.join(path)).unwrap();
    }
    assert_eq!(
        git(&repo.0, &["diff", "--no-renames", "--name-status"]),
        "D\tagain.txt\nD\tempty.txt\nD\tgone.txt\n"
    );
    let shown = |args: [&str; 2]| {
        changes(
            &Viewer::open(&mut work(&repo.0, &home.0, &args))
                .everything()
                .1,
        )
    };
    assert_eq!(shown(["INDEX", "WORK"]), expected(&[]));
    for other in ["INDEX", "WORK"] {
        assert_eq!(
            shown(["HEAD", other]),
            expected(&[("again.txt", "deleted")])
        );
    }
    matches_git(&repo.0, &home.0, &[], "gone");
}

// US-035: the index holds no commit for a marked repository.
#[test]
fn a_marked_repository_is_refused_as_nested_or_left_out() {
    let repo = repository();
    let home = Folder::new();
    repo.write("module/file", "content\n");
    git(&repo.0.join("module"), &["init", "--quiet", "--template="]);
    git(&repo.0.join("module"), &["add", "file"]);
    git(
        &repo.0.join("module"),
        &["commit", "--quiet", "-m", "inner"],
    );
    git(&repo.0, &["add", "-N", "module"]);
    assert!(git(&repo.0, &["ls-files", "-s", "module"]).starts_with("160000 "));

    let staged = Viewer::open(&mut work(&repo.0, &home.0, &["HEAD", "INDEX"]));
    assert!(!staged.everything().1.contains_key(&hex("module")));
    for args in [["HEAD", "WORK"], ["INDEX", "WORK"]] {
        assert_eq!(
            refused(&mut work(&repo.0, &home.0, &args)),
            "Between: nested repository requires separate authorization; to leave it out, ignore its folder, for example in .git/info/exclude\n"
        );
    }
    repo.write(".git/info/exclude", "module/\n");
    for args in [["HEAD", "WORK"], ["INDEX", "WORK"]] {
        let files = Viewer::open(&mut work(&repo.0, &home.0, &args))
            .everything()
            .1;
        assert!(files.keys().all(|path| !path.starts_with(&hex("module"))));
    }
}

#[test]
fn a_personal_rule_only_hides_untracked_files() {
    let repo = Folder::new();
    git(&repo.0, &["init", "--quiet", "-b", "main", "--template="]);
    repo.write("tracked.secret", "one\n");
    repo.commit("first");
    repo.write("tracked.secret", "two\n");
    repo.write(".git/info/exclude", "!exclude-wins.secret\n*.tmp\n");
    repo.write(".gitignore", "!root-wins.secret\n");
    repo.write("folder/.gitignore", "!nested-wins.secret\n");
    for path in [
        "hidden.secret",
        "folder/hidden.secret",
        "exclude-wins.secret",
        "root-wins.secret",
        "folder/nested-wins.secret",
        "personal-loses.tmp",
        "plain.txt",
    ] {
        repo.write(path, "untracked\n");
    }
    let shown = |home: &Folder| {
        let mut command = work(&repo.0, &home.0, &["INDEX", "WORK"]);
        changes(&Viewer::open(&mut command).everything().1)
    };
    let mut list = vec![
        (".gitignore", "added"),
        ("exclude-wins.secret", "added"),
        ("folder/.gitignore", "added"),
        ("folder/nested-wins.secret", "added"),
        ("plain.txt", "added"),
        ("root-wins.secret", "added"),
        ("tracked.secret", "modified"),
    ];
    let personal = home("*.secret\n!personal-loses.tmp\n");
    assert_eq!(shown(&personal), expected(&list));
    matches_git(&repo.0, &personal.0, &[], "precedence");

    list.extend([
        ("hidden.secret", "added"),
        ("folder/hidden.secret", "added"),
    ]);
    assert_eq!(shown(&Folder::new()), expected(&list));
}

// The file belongs to the user, who may keep it elsewhere through links.
#[test]
fn the_personal_file_is_found_as_git_finds_it() {
    let repo = repository();
    repo.write("notes.private", "hidden\n");
    let visible = |command: &mut Command| {
        let files = Viewer::open(command).everything().1;
        files.contains_key(&hex("notes.private"))
    };
    let args = ["HEAD", "WORK"];
    let real = home("*.private\n");
    let place = Folder::new();
    assert!(!visible(&mut work(&repo.0, &real.0, &args)));

    let linked_file = place.0.join("file");
    fs::create_dir_all(linked_file.join(".config/git")).unwrap();
    symlink(real.0.join(PERSONAL), linked_file.join(PERSONAL)).unwrap();
    let linked_folder = place.0.join("folder");
    fs::create_dir(&linked_folder).unwrap();
    symlink(real.0.join(".config"), linked_folder.join(".config")).unwrap();
    let linked_home = place.0.join("home");
    symlink(&real.0, &linked_home).unwrap();
    for home in [&linked_file, &linked_folder, &linked_home] {
        assert!(!visible(&mut work(&repo.0, home, &args)), "{home:?}");
    }

    // Missing at any level means no rules, as in Git.
    let dangling = place.0.join("dangling");
    fs::create_dir_all(dangling.join(".config/git")).unwrap();
    symlink("missing", dangling.join(PERSONAL)).unwrap();
    let blocked = place.0.join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join(".config"), "a file\n").unwrap();
    for home in [&dangling, &blocked, &place.0.join("missing")] {
        assert!(visible(&mut work(&repo.0, home, &args)), "{home:?}");
        matches_git(&repo.0, home, &[], "no personal file");
    }

    // Without a home folder there is no such file, unless a variable names it.
    let mut command = between(&repo.0, &args);
    assert!(visible(&mut command));
    assert!(!visible(
        command.env("XDG_CONFIG_HOME", real.0.join(".config"))
    ));
}

type Prepare = fn(&Path);

/// Replace the personal ignore file by something that cannot be used.
const UNUSABLE: [(&str, Prepare); 8] = [
    ("folder", |path| fs::create_dir(path).unwrap()),
    ("pipe", |path| {
        let made = output(Command::new("/usr/bin/mkfifo").arg(path));
        assert!(made.status.success());
    }),
    ("device", |path| symlink("/dev/zero", path).unwrap()),
    ("loop", |path| symlink("ignore", path).unwrap()),
    ("no permission", |path| {
        fs::write(path, "secret-rule\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    }),
    ("too large", |path| {
        fs::write(path, "#\n".repeat(33 * 1024)).unwrap()
    }),
    ("not text", |path| {
        fs::write(path, "secret-rule\0\n").unwrap()
    }),
    ("complex rule", |path| {
        fs::write(path, "*s*e*c*r*e*t\n").unwrap()
    }),
];

// SR-38, SR-39: the ignore status would be unknown. Other comparisons do not
// open the file, so they do not notice.
#[test]
fn an_unusable_personal_file_stops_only_working_copy_comparisons() {
    let repo = repository();
    for (name, prepare) in UNUSABLE {
        let home = Folder::new();
        fs::create_dir_all(home.0.join(".config/git")).unwrap();
        prepare(&home.0.join(PERSONAL));
        for args in [["HEAD", "WORK"], ["WORK", "INDEX"]] {
            let text = refused(&mut work(&repo.0, &home.0, &args));
            assert_eq!(text, PERSONAL_ERROR, "{name}");
        }
        for args in [["main", "HEAD"], ["HEAD", "INDEX"]] {
            Viewer::open(&mut work(&repo.0, &home.0, &args)).everything();
        }
    }
}

// SR-28: opening any of these would fail.
#[test]
fn ignored_files_are_never_opened() {
    let repo = repository();
    let home = home("*.private\nprivate-folder/\n");
    repo.write(".git/info/exclude", "*.excluded\n");
    repo.write(".gitignore", "*.ignored\nignored-folder/\n");
    let closed = fs::Permissions::from_mode(0o000);
    let mut paths = Vec::new();
    for ending in ["private", "excluded", "ignored"] {
        repo.write(&format!("a.{ending}"), "secret\n");
        paths.push(repo.0.join(format!("a.{ending}")));
        let pipe = repo.0.join(format!("pipe.{ending}"));
        assert!(
            output(Command::new("/usr/bin/mkfifo").arg(pipe))
                .status
                .success()
        );
    }
    for folder in ["private-folder", "ignored-folder"] {
        repo.write(&format!("{folder}/a"), "secret\n");
        paths.push(repo.0.join(folder));
    }
    for path in &paths {
        fs::set_permissions(path, closed.clone()).unwrap();
    }
    let files = Viewer::open(&mut work(&repo.0, &home.0, &["INDEX", "WORK"]))
        .everything()
        .1;
    assert_eq!(changes(&files), expected(&[(".gitignore", "added")]));

    // Without the personal rules the same files are needed, and refused.
    refused(&mut work(&repo.0, &Folder::new().0, &["INDEX", "WORK"]));
    for path in &paths {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[test]
fn later_edits_do_not_reach_an_open_comparison() {
    let repo = changed_repository();
    let home = home("*.private\n");
    let viewers = [["HEAD", "WORK"], ["WORK", "INDEX"]]
        .map(|args| Viewer::open(&mut work(&repo.0, &home.0, &args)));
    let before = viewers.each_ref().map(Viewer::everything);
    let opened = |viewer: &Viewer, files: &BTreeMap<String, (Value, Value)>, path: &str| {
        let id = files[&hex(path)].0["id"].as_str().unwrap().to_owned();
        viewer.detail(&id, true, 0)
    };
    for (viewer, (_, files)) in viewers.iter().zip(&before) {
        for path in ["Cargo.lock", "large.txt"] {
            assert_eq!(opened(viewer, files, path)["kind"], "text");
        }
    }
    repo.write("Cargo.lock", "version = 3\n");
    fs::remove_file(repo.0.join("large.txt")).unwrap();
    repo.write("unstaged.txt", "edited again\n");
    repo.write("another.txt", "another\n");
    repo.write("folder/new.txt", "edited again\n");
    fs::remove_file(repo.0.join("new.bin")).unwrap();
    home.write(PERSONAL, "*\n");
    git(&repo.0, &["add", "both.txt"]);
    for (viewer, before) in viewers.iter().zip(&before) {
        assert!(viewer.everything() == *before);
        for path in ["Cargo.lock", "large.txt"] {
            assert_eq!(
                opened(viewer, &before.1, path),
                json!({"kind": "unavailable", "reason": "changed"})
            );
        }
    }
}

// SR-39, SR-40: only an explicit refresh reads the files and rules again. One
// that fails keeps the comparison, and a later one can work.
#[test]
fn a_refresh_shows_the_working_copy_of_that_moment() {
    let repo = repository();
    let home = home("*.private\n");
    repo.write("edited.txt", "first edit\n");
    for path in ["a.private", "b.hidden", "c.ignored", "d.txt"] {
        repo.write(path, "untracked\n");
    }
    let mut viewer = Viewer::open(&mut work(&repo.0, &home.0, &["HEAD", "WORK"]));
    assert_eq!(
        viewer.scopes,
        json!(["session:read", "diff:read", "context:read", "diff:refresh"])
    );
    let (title, first) = viewer.everything();
    assert_eq!(
        changes(&first),
        expected(&[
            ("edited.txt", "modified"),
            ("b.hidden", "added"),
            ("c.ignored", "added"),
            ("d.txt", "added"),
        ])
    );

    repo.write("edited.txt", "second edit\n");
    repo.write("new.txt", "new\n");
    fs::remove_file(repo.0.join("image.bin")).unwrap();
    fs::remove_file(repo.0.join("d.txt")).unwrap();
    repo.write(".gitignore", "*.ignored\n");
    home.write(PERSONAL, "*.hidden\n");
    assert!(viewer.everything() == (title.clone(), first));
    assert_eq!(viewer.refresh(), "refreshed");
    let second = viewer.everything();
    assert_eq!(second.0, title);
    assert_eq!(
        changes(&second.1),
        expected(&[
            (".gitignore", "added"),
            ("a.private", "added"),
            ("edited.txt", "modified"),
            ("image.bin", "deleted"),
            ("new.txt", "added"),
        ])
    );
    let edited = second.1[&hex("edited.txt")].1.to_string();
    assert!(edited.contains("\"second edit\"") && !edited.contains("first edit"));

    repo.write("later.txt", "later\n");
    home.write(PERSONAL, "*.hidden\0\n");
    assert_eq!(viewer.refresh(), "changed");
    assert!(viewer.everything() == second);
    fs::remove_file(home.0.join(PERSONAL)).unwrap();
    assert_eq!(viewer.refresh(), "refreshed");
    assert_eq!(viewer.generation, 3);
    let mut third = changes(&second.1);
    third.extend(expected(&[("b.hidden", "added"), ("later.txt", "added")]));
    third.sort();
    assert_eq!(changes(&viewer.everything().1), third);
}

// SR-25, SR-26.
#[test]
fn a_working_copy_session_leaves_everything_unchanged() {
    let (repo, place, git_dir, common) = linked();
    let tree = Folder(place.0.join("linked tree"));
    let home = home("*.private\n");
    for folder in [&repo, &tree] {
        folder.write("edited.txt", "staged\n");
        git(&folder.0, &["add", "edited.txt"]);
        folder.write("edited.txt", "not staged\n");
        folder.write("Cargo.lock", "version = 9\n");
        folder.write("notes.private", "hidden\n");
        folder.write("new.txt", "new\n");
    }
    let grants = [
        "--allow-git-dir",
        git_dir.to_str().unwrap(),
        "--allow-common-git-dir",
        common.to_str().unwrap(),
    ];
    let contents = || {
        let mut tree = Tree::new();
        for folder in [&repo, &place, &home] {
            record(&folder.0, &mut tree);
        }
        tree
    };
    let before = contents();
    for (folder, grants) in [(&repo, &[] as &[&str]), (&tree, &grants)] {
        for endpoints in [["HEAD", "WORK"], ["INDEX", "WORK"], ["WORK", "main"]] {
            let args = [&endpoints, grants].concat();
            let mut viewer = Viewer::open(&mut work(&folder.0, &home.0, &args));
            assert_eq!(viewer.refresh(), "refreshed");
            let files = viewer.everything().1;
            assert!(files.contains_key(&hex("new.txt")));
            assert!(!files.contains_key(&hex("notes.private")));
            for (file, _) in files.values() {
                if !file["closed"].is_null() {
                    let opened = viewer.detail(file["id"].as_str().unwrap(), true, 0);
                    assert_eq!(opened["kind"], "text");
                }
            }
            viewer.close();
        }
    }
    assert!(contents() == before, "a file changed");
    matches_git(&tree.0, &home.0, &grants, "linked worktree");
}

#[test]
fn refusals_say_what_to_do() {
    let home = Folder::new();
    let refusal = |repo: &Folder, args: &[&str]| refused(&mut work(&repo.0, &home.0, args));
    let repo = repository();
    for args in [
        vec!["WORK", "WORK"],
        vec!["HEAD", "WORK", "--mode", "merge-base"],
        vec!["WORK", "INDEX", "--mode", "merge-base"],
    ] {
        assert_eq!(
            refusal(&repo, &args),
            "Between: unsupported comparison endpoints or mode\n"
        );
    }

    repo.write("secret-name/.git/HEAD", "ref: refs/heads/main\n");
    assert_eq!(
        refusal(&repo, &["HEAD", "WORK"]),
        "Between: nested repository requires separate authorization; to leave it out, ignore its folder, for example in .git/info/exclude\n"
    );
    repo.write(".git/info/exclude", "secret-name/\n");
    Viewer::open(&mut work(&repo.0, &home.0, &["HEAD", "WORK"])).close();

    fs::hard_link(repo.0.join("edited.txt"), repo.0.join("secret-name.txt")).unwrap();
    assert_eq!(
        refusal(&repo, &["HEAD", "WORK"]),
        "Between: repository path is unavailable or has an unexpected file type; if files changed while they were read, run the command again; files with several hard links, without read permission or on another volume are not supported\n"
    );
    fs::remove_file(repo.0.join("secret-name.txt")).unwrap();

    repo.write("edited.txt", "ours\n");
    repo.commit("ours");
    git(&repo.0, &["checkout", "--quiet", "main"]);
    repo.write("edited.txt", "theirs\n");
    repo.commit("theirs");
    let merge = output(
        Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=f@example.invalid",
            ])
            .args(["merge", "--quiet", "topic"])
            .current_dir(&repo.0)
            .env("HOME", &home.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1"),
    );
    assert_eq!(merge.status.code(), Some(1), "expected a conflict");
    for args in [["HEAD", "WORK"], ["INDEX", "WORK"], ["HEAD", "INDEX"]] {
        assert_eq!(
            refusal(&repo, &args),
            "Between: Git index contains unmerged entries; resolve the conflicts first\n"
        );
    }
}
