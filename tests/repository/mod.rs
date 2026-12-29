//! US-031: the real binary with repositories that this suite creates.
//! SR-05, SR-08 to SR-14, SR-25 to SR-32, SR-38; T-06 to T-08, T-11, T-14.
use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::{ffi::OsStringExt, fs::MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicUsize, Ordering};

mod names;
mod personal;
mod review;
mod work;

/// Git reads no configuration from outside the repository.
fn git_command(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .args(["-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0"])
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_AUTHOR_DATE", "2001-02-03T04:05:06Z")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_DATE", "2001-02-03T04:05:06Z");
    command
}

fn git(folder: &Path, args: &[&str]) -> String {
    let output = output(&mut git_command(folder, args));
    assert!(output.status.success(), "git {args:?} failed");
    String::from_utf8(output.stdout).unwrap()
}

fn output(command: &mut Command) -> Output {
    spawn_child(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .unwrap()
    .wait_with_output()
    .unwrap()
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "between-us-031-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        // The temporary folder is behind an alias on macOS.
        Self(path.canonicalize().unwrap())
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn commit(&self, message: &str) {
        git(&self.0, &["add", "--all"]);
        git(&self.0, &["commit", "--quiet", "-m", message]);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn numbered(count: usize) -> String {
    let lines: Vec<_> = (0..count).map(|n| format!("line {n}\n")).collect();
    lines.concat()
}

/// `main` and `topic` diverge after one shared commit. `topic` is checked out.
fn repository() -> Folder {
    let folder = Folder::new();
    git(&folder.0, &["init", "--quiet", "-b", "main", "--template="]);
    folder.write("edited.txt", "one\ntwo\nthree\n");
    folder.write("old name.txt", numbered(40));
    folder.write("removed.txt", "removed\n");
    folder.write("image.bin", b"\0old");
    folder.write("Cargo.lock", "version = 1\n");
    folder.commit("shared");
    git(&folder.0, &["checkout", "--quiet", "-b", "topic"]);
    folder.write("edited.txt", "one\nTWO\nthree\n");
    git(&folder.0, &["mv", "old name.txt", "new name.txt"]);
    fs::remove_file(folder.0.join("removed.txt")).unwrap();
    folder.write("image.bin", b"\0new!");
    folder.write("Cargo.lock", "version = 2\n");
    folder.write("long.txt", numbered(5000));
    folder.commit("topic");
    git(&folder.0, &["checkout", "--quiet", "main"]);
    folder.write("main-only.txt", "main\n");
    folder.commit("main");
    git(&folder.0, &["checkout", "--quiet", "topic"]);
    folder
}

fn between(folder: &Path, args: &[impl AsRef<OsStr>]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_between"));
    command.args(args).current_dir(folder);
    // No test may read the real configuration of Git or the real ignore file.
    for variable in [
        "HOME",
        "XDG_CONFIG_HOME",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ] {
        command.env_remove(variable);
    }
    command
}

fn name(folder: &Folder) -> String {
    folder.0.file_name().unwrap().to_str().unwrap().to_owned()
}

fn hex(text: &str) -> String {
    let digits: Vec<_> = text.bytes().map(|byte| format!("{byte:02x}")).collect();
    digits.concat()
}

struct Viewer {
    process: Demo,
    token: String,
    id: String,
    scopes: Value,
    generation: u64,
}

impl Viewer {
    fn open(command: &mut Command) -> Self {
        let process = Demo::launch(command);
        let token = process.redeem();
        let mut viewer = Self {
            process,
            token,
            id: String::new(),
            scopes: Value::Null,
            generation: 1,
        };
        let mut session = viewer.read(json!({"op": "session:read", "resource": null}));
        assert!(
            [
                json!(["session:read", "diff:read", "context:read"]),
                json!(["session:read", "diff:read", "context:read", "diff:refresh"])
            ]
            .contains(&session["scopes"])
        );
        viewer.scopes = session["scopes"].take();
        assert_eq!(session["generation"], 1);
        viewer.id = session["comparison"].as_str().unwrap().to_owned();
        assert_eq!(viewer.id.len(), 32);
        viewer
    }

    fn read(&self, request: Value) -> Value {
        let reply = self.send(request);
        status(&reply, 200);
        let (_, body) = reply.split_once("\r\n\r\n").unwrap();
        serde_json::from_str::<Value>(body).unwrap()["result"].take()
    }

    fn send(&self, mut request: Value) -> String {
        request["v"] = json!(11);
        request["id"] = json!(1);
        let headers = format!(
            "{}Authorization: Bearer {}\r\n",
            self.process.headers(),
            self.token
        );
        self.process
            .roundtrip("POST", "/api/rpc", &headers, &request.to_string())
    }

    /// Refresh, and check that only a success advances the generation.
    fn refresh(&mut self) -> String {
        let mut result = self.read(self.refresh_request());
        let Value::String(outcome) = result["outcome"].take() else {
            panic!("refresh without an outcome")
        };
        self.generation += u64::from(outcome == "refreshed");
        assert_eq!(
            result,
            json!({"id": self.id, "generation": self.generation, "outcome": null})
        );
        outcome
    }

    fn refresh_request(&self) -> Value {
        json!({"op": "diff:refresh", "resource": self.id, "generation": self.generation})
    }

    fn manifest(&self) -> Value {
        self.read(
            json!({"op": "diff:manifest", "resource": self.id, "generation": self.generation,
            "after": 0}),
        )
    }

    fn detail(&self, file: &str, open: bool, after: usize) -> Value {
        self.read(
            json!({"op": "diff:detail", "resource": self.id, "generation": self.generation,
            "fileId": file, "open": open, "after": after}),
        )["detail"]
            .take()
    }

    /// The description, and every change with its first detail.
    fn everything(&self) -> (String, BTreeMap<String, (Value, Value)>) {
        let mut list = self.manifest();
        let files = list["files"].as_array().unwrap();
        assert_eq!(list["total"], files.len());
        let files = files
            .iter()
            .map(|file| {
                let path = [&file["newPath"], &file["oldPath"]]
                    .into_iter()
                    .find_map(Value::as_str)
                    .unwrap();
                let detail = self.detail(file["id"].as_str().unwrap(), false, 0);
                (path.to_owned(), (file.clone(), detail))
            })
            .collect();
        let Value::String(text) = list["text"].take() else {
            panic!("comparison without a description")
        };
        (text, files)
    }

    fn close(mut self) {
        let stopped = spawn_child(
            Command::new("/bin/kill")
                .arg("-TERM")
                .arg(self.process.child.id().to_string()),
        )
        .unwrap()
        .wait()
        .unwrap();
        assert!(stopped.success());
        self.process.exit("interrupted", Some(&self.token));
    }
}

fn changes(files: &BTreeMap<String, (Value, Value)>) -> Vec<(String, String)> {
    let mut changes: Vec<_> = files
        .iter()
        .map(|(path, (file, _))| (path.clone(), file["change"].as_str().unwrap().to_owned()))
        .collect();
    changes.sort();
    changes
}

fn expected(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut list: Vec<_> = list
        .iter()
        .map(|(path, change)| (hex(path), (*change).to_owned()))
        .collect();
    list.sort();
    list
}

/// A refusal prints one line, no URL, and nothing from the repository.
fn refused(command: &mut Command) -> String {
    let output = output(command);
    assert!(!output.status.success(), "accepted");
    assert!(output.stdout.is_empty(), "output on a refusal");
    let text = String::from_utf8(output.stderr).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.starts_with("Between: ") && text.ends_with('\n'),
        "{text}"
    );
    for forbidden in ["ticket", "http", "edited.txt", "line 1"] {
        assert!(!text.contains(forbidden), "{text}");
    }
    text
}

const TOPIC: &[(&str, &str)] = &[
    ("edited.txt", "modified"),
    ("new name.txt", "renamed"),
    ("removed.txt", "deleted"),
    ("image.bin", "modified"),
    ("Cargo.lock", "modified"),
    ("long.txt", "added"),
];

#[test]
fn defaults_explicit_arguments_and_another_folder_agree() {
    let repo = repository();
    let elsewhere = Folder::new();
    let path = repo.0.to_str().unwrap();
    let first = Viewer::open(&mut between(&repo.0, &[] as &[&str])).everything();
    assert_eq!(
        first.0,
        format!("{}: main → HEAD (since they diverged)", name(&repo))
    );
    assert_eq!(changes(&first.1), expected(TOPIC));
    for (folder, args) in [
        (&repo, vec!["main", "HEAD", "--repo", "."]),
        (&repo, vec!["main"]),
        (&elsewhere, vec!["--repo", path]),
        (
            &elsewhere,
            vec!["--repo", path, "main", "--mode", "merge-base"],
        ),
    ] {
        assert!(Viewer::open(&mut between(&folder.0, &args)).everything() == first);
    }
}

// Git's own variables would select another repository, or none.
#[test]
fn git_environment_variables_are_ignored() {
    let repo = repository();
    let other = Folder::new();
    let mut command = between(&repo.0, &[] as &[&str]);
    for variable in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env(variable, &other.0);
    }
    let (text, files) = Viewer::open(&mut command).everything();
    assert!(text.starts_with(&name(&repo)));
    assert_eq!(changes(&files), expected(TOPIC));
}

#[test]
fn committed_modes_and_every_kind_of_change_are_shown() {
    let repo = repository();
    let direct = Viewer::open(&mut between(
        &repo.0,
        &["main", "topic", "--mode", "direct"],
    ));
    let (text, files) = direct.everything();
    assert_eq!(text, format!("{}: main → topic", name(&repo)));
    let mut all = TOPIC.to_vec();
    all.push(("main-only.txt", "deleted"));
    assert_eq!(changes(&files), expected(&all));

    let (file, detail) = &files[&hex("new name.txt")];
    assert_eq!(file["oldPath"], hex("old name.txt"));
    assert_eq!(detail["kind"], "metadata");
    assert_eq!(files[&hex("image.bin")].1["kind"], "binary");
    assert_eq!(files[&hex("image.bin")].1["new"]["size"], 5);
    let removed = &files[&hex("removed.txt")].1;
    assert_eq!(removed["hunks"][0]["rows"][0]["text"], "removed");

    let (file, detail) = &files[&hex("Cargo.lock")];
    assert_eq!(
        (&file["closed"], &detail["kind"]),
        (&json!("lockfile"), &json!("closed"))
    );
    let opened = direct.detail(file["id"].as_str().unwrap(), true, 0);
    assert_eq!(opened["hunks"][0]["rows"].as_array().unwrap().len(), 2);

    let (file, first) = &files[&hex("long.txt")];
    let mut page = first.clone();
    let mut received = 0;
    let mut pages = 0;
    loop {
        assert!(page["total"] == 5000 && page["after"] == received);
        for row in page["hunks"][0]["rows"].as_array().unwrap() {
            assert_eq!(row["text"], format!("line {received}"));
            received += 1;
        }
        pages += 1;
        if received == 5000 {
            break;
        }
        page = direct.detail(file["id"].as_str().unwrap(), false, received);
    }
    assert_eq!(pages, 3);
}

#[test]
fn staged_changes_are_shown_without_working_copy_changes() {
    let repo = repository();
    repo.write("edited.txt", "staged\n");
    git(&repo.0, &["add", "edited.txt"]);
    repo.write("edited.txt", "not staged\n");
    repo.write("untracked.txt", "not staged\n");
    let (text, files) = Viewer::open(&mut between(&repo.0, &["HEAD", "INDEX"])).everything();
    assert_eq!(text, format!("{}: HEAD → staged changes", name(&repo)));
    assert_eq!(changes(&files), expected(&[("edited.txt", "modified")]));
    let detail = files[&hex("edited.txt")].1.to_string();
    assert!(detail.contains("\"staged\"") && !detail.contains("not staged"));
    let (text, _) = Viewer::open(&mut between(&repo.0, &["INDEX"])).everything();
    assert_eq!(text, format!("{}: staged changes → HEAD", name(&repo)));
}

// The comparison is fixed at the start.
#[test]
fn later_changes_do_not_reach_an_open_comparison() {
    let repo = repository();
    repo.write("edited.txt", "staged\n");
    repo.write("Cargo.lock", "version = 3\n");
    git(&repo.0, &["add", "--all"]);
    let lock = git(&repo.0, &["rev-parse", ":Cargo.lock"]);
    let committed = Viewer::open(&mut between(&repo.0, &["main", "topic"]));
    let staged = Viewer::open(&mut between(&repo.0, &["HEAD", "INDEX"]));
    let before = (committed.everything(), staged.everything());

    git(&repo.0, &["commit", "--quiet", "-m", "moved"]);
    git(&repo.0, &["branch", "--quiet", "--force", "main", "HEAD"]);
    repo.write("edited.txt", "edited again\n");
    repo.write("another.txt", "another\n");
    git(&repo.0, &["add", "--all"]);
    fs::remove_file(repo.0.join("new name.txt")).unwrap();
    assert!((committed.everything(), staged.everything()) == before);

    let lock = lock.trim();
    let object = repo
        .0
        .join(".git/objects")
        .join(&lock[..2])
        .join(&lock[2..]);
    fs::remove_file(object).unwrap();
    let id = before.1.1[&hex("Cargo.lock")].0["id"].as_str().unwrap();
    assert_eq!(
        staged.detail(id, true, 0),
        json!({"kind": "unavailable", "reason": "unreadable"})
    );
    assert!(staged.everything() == before.1);
}

// US-033, SR-40: only an explicit refresh reads the index again, and the commit
// chosen at the start stays, also when its branch moves.
#[test]
fn a_refresh_shows_the_staged_changes_of_that_moment() {
    let repo = repository();
    repo.write("edited.txt", "staged\n");
    git(&repo.0, &["add", "edited.txt"]);
    let mut viewer = Viewer::open(&mut between(&repo.0, &["HEAD", "INDEX"]));
    assert_eq!(
        viewer.scopes,
        json!(["session:read", "diff:read", "context:read", "diff:refresh"])
    );
    let (text, before) = viewer.everything();
    assert_eq!(changes(&before), expected(&[("edited.txt", "modified")]));

    repo.write("added.txt", "added\n");
    repo.write("removed.txt", "again\n");
    repo.write("long.txt", numbered(4999));
    git(&repo.0, &["add", "added.txt", "removed.txt", "long.txt"]);
    git(&repo.0, &["reset", "--quiet", "HEAD", "edited.txt"]);
    assert!(viewer.everything() == (text.clone(), before));
    assert_eq!(viewer.refresh(), "refreshed");
    let staged = expected(&[
        ("added.txt", "added"),
        ("removed.txt", "added"),
        ("long.txt", "modified"),
    ]);
    let (title, files) = viewer.everything();
    assert_eq!((&title, changes(&files)), (&text, staged.clone()));

    git(&repo.0, &["commit", "--quiet", "-m", "moved"]);
    assert_eq!(viewer.refresh(), "refreshed");
    assert_eq!(viewer.generation, 3);
    assert_eq!(changes(&viewer.everything().1), staged);
    viewer.close();
}

// US-033: an ordinary failure keeps the session, the files and the paging.
#[test]
fn a_failed_refresh_keeps_the_comparison_until_a_later_one_works() {
    let repo = repository();
    repo.write("long.txt", "changed\n".repeat(3000));
    git(&repo.0, &["add", "long.txt"]);
    let mut viewer = Viewer::open(&mut between(&repo.0, &["HEAD", "INDEX"]));
    let before = viewer.everything();
    let id = before.1[&hex("long.txt")].0["id"].as_str().unwrap();
    let total = before.1[&hex("long.txt")].1["total"].clone();

    let index = repo.0.join(".git/index");
    let saved = fs::read(&index).unwrap();
    let blob = git(&repo.0, &["rev-parse", "HEAD:edited.txt"]);
    let stages: Vec<_> = (1..=3)
        .map(|stage| format!("100644 {} {stage}\tconflict.txt\n", blob.trim()))
        .collect();
    let place = Folder::new();
    place.write("stages", stages.concat());
    let input = fs::File::open(place.0.join("stages")).unwrap();
    let added = spawn_child(
        Command::new("git")
            .args(["update-index", "--index-info"])
            .current_dir(&repo.0)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(input),
    )
    .unwrap()
    .wait()
    .unwrap();
    assert!(added.success());
    for (content, outcome) in [
        (None, "unsupported"),
        (Some(b"damaged".to_vec()), "unreadable"),
    ] {
        if let Some(content) = content {
            fs::write(&index, content).unwrap();
        }
        assert_eq!(viewer.refresh(), outcome);
        assert!(viewer.everything() == before);
        let page = viewer.detail(id, false, 2048);
        assert_eq!((&page["total"], &page["after"]), (&total, &json!(2048)));
    }
    fs::write(&index, saved).unwrap();
    git(&repo.0, &["rm", "--quiet", "--cached", "edited.txt"]);
    assert_eq!(viewer.refresh(), "refreshed");
    assert_eq!(
        changes(&viewer.everything().1),
        expected(&[("long.txt", "modified"), ("edited.txt", "deleted")])
    );
}

// SR-10 to SR-14: two commits cannot change, so nothing can ask for a refresh.
#[test]
fn a_committed_comparison_has_no_refresh() {
    let repo = repository();
    let viewer = Viewer::open(&mut between(&repo.0, &["main", "topic"]));
    assert_eq!(
        viewer.scopes,
        json!(["session:read", "diff:read", "context:read"])
    );
    let before = viewer.everything();
    status(&viewer.send(viewer.refresh_request()), 403);
    assert!(viewer.everything() == before);
}

#[test]
fn refusals_happen_before_any_launch() {
    let repo = repository();
    let empty = Folder::new();
    let missing = empty.0.join("missing");
    let missing = missing.to_str().unwrap();
    fs::create_dir(repo.0.join("folder")).unwrap();
    // Accepted as endpoints, and then refused because the folder does not exist.
    for args in [
        vec!["WORK"],
        vec!["HEAD", "WORK"],
        vec!["WORK", "HEAD"],
        vec!["INDEX", "WORK", "--mode", "direct"],
    ] {
        let mut args = args;
        args.extend(["--repo", missing]);
        assert_eq!(
            refused(between(&empty.0, &args).env("HOME", &empty.0)),
            "Between: repository path is unavailable or has an unexpected file type\n"
        );
    }
    for args in [
        vec!["--demo", "main"],
        vec!["--demo", "main", "HEAD"],
        vec!["--demo", "--repo", "."],
        vec!["--repo", ".", "--demo"],
        vec!["--demo", "--mode", "direct"],
        vec!["--demo", "--allow-git-dir", "/x"],
        vec!["--demo", "--allow-common-git-dir", "/x"],
        vec!["--demo", "WORK"],
        vec!["main", "HEAD", "topic"],
        vec!["--mode", "other"],
        vec!["--mode"],
        vec!["--repo"],
        vec!["--repo", "--open"],
        vec!["--repo", ""],
        vec!["--repo", ".", "--repo", "."],
        vec!["-x"],
        vec!["-"],
        vec!["--"],
        vec!["--ticket-ttl", "0s"],
    ] {
        assert!(
            refused(&mut between(&repo.0, &args)).contains("unsupported arguments"),
            "{args:?}"
        );
    }
    let layout = "Between: unsupported repository layout; the folder must be the top folder of a worktree, not a subfolder\n";
    for (folder, args, message) in [
        (&empty.0, vec![], layout),
        (&repo.0.join("folder"), vec![], layout),
        (&repo.0, vec!["--repo", "folder"], layout),
        (
            &empty.0,
            vec!["--repo", missing],
            "Between: repository path is unavailable or has an unexpected file type\n",
        ),
        (
            &repo.0,
            vec!["absent"],
            "Between: revision missing or unborn; name another base: between BASE\n",
        ),
        (
            &repo.0,
            vec!["HEAD", "INDEX", "--mode", "merge-base"],
            "Between: unsupported comparison endpoints or mode\n",
        ),
        (
            &repo.0,
            vec!["--allow-git-dir", "/x"],
            "Between: repository metadata does not match the authorized layout\n",
        ),
    ] {
        assert_eq!(refused(&mut between(folder, &args)), message);
    }
}

fn linked() -> (Folder, Folder, PathBuf, PathBuf) {
    let repo = repository();
    git(&repo.0, &["checkout", "--quiet", "main"]);
    let place = Folder::new();
    let worktree = place.0.join("linked tree");
    let path = worktree.to_str().unwrap();
    git(&repo.0, &["worktree", "add", "--quiet", path, "topic"]);
    let common = repo.0.join(".git");
    let git_dir = common.join("worktrees/linked-tree");
    assert!(git_dir.is_dir());
    (repo, place, git_dir, common)
}

#[test]
fn a_linked_worktree_opens_only_with_both_grants() {
    let (_repo, place, git_dir, common) = linked();
    let worktree = place.0.join("linked tree");
    let (git_text, common_text) = (git_dir.to_str().unwrap(), common.to_str().unwrap());
    assert_eq!(
        refused(&mut between(&worktree, &[] as &[&str])),
        format!(
            "Between: explicit Git directory grant required; if you trust this location, add --allow-git-dir {git_text}\n"
        )
    );
    assert_eq!(
        refused(&mut between(&worktree, &["--allow-git-dir", git_text])),
        format!(
            "Between: explicit common directory grant required; if you trust this location, add --allow-common-git-dir {common_text}\n"
        )
    );
    let args = [
        "--allow-git-dir",
        git_text,
        "--allow-common-git-dir",
        common_text,
    ];
    let (text, files) = Viewer::open(&mut between(&worktree, &args)).everything();
    assert_eq!(text, "linked tree: main → HEAD (since they diverged)");
    assert_eq!(changes(&files), expected(TOPIC));

    let mismatch = "Between: repository metadata does not match the authorized layout\n";
    for args in [
        [
            "--allow-git-dir",
            common_text,
            "--allow-common-git-dir",
            common_text,
        ],
        [
            "--allow-git-dir",
            git_text,
            "--allow-common-git-dir",
            git_text,
        ],
        ["--allow-git-dir", "/", "--allow-common-git-dir", "/"],
    ] {
        assert_eq!(refused(&mut between(&worktree, &args)), mismatch);
    }
    // Only the common directory: the first location is still missing.
    let only = ["--allow-common-git-dir", common_text];
    assert!(
        refused(&mut between(&worktree, &only)).contains(&format!("--allow-git-dir {git_text}\n"))
    );
}

// The location comes from a file in the repository.
#[test]
fn a_hostile_pointer_is_printed_escaped_and_never_opened() {
    let folder = Folder::new();
    folder.write(
        ".git",
        b"gitdir: /x/\x1b[2J\x07\xff'$(id)\\\xe2\x80\xae;\xc2\x85\n".as_slice(),
    );
    assert_eq!(
        refused(&mut between(&folder.0, &[] as &[&str])),
        "Between: explicit Git directory grant required; if you trust this location, add --allow-git-dir $'/x/\\x1b[2J\\x07\\xff\\'$(id)\\\\\\xe2\\x80\\xae;\\xc2\\x85'\n"
    );
}

/// The printed option is a single word with the same bytes in both shells.
#[test]
fn the_printed_option_can_be_pasted() {
    let folder = Folder::new();
    let path = b"/x/ab\x1bcd 'e' \"f\" \\ $HOME `g` !h \xff0 \xc3\xa9 *~#";
    folder.write(".git", [b"gitdir: ".as_slice(), path, b"\n"].concat());
    let text = refused(&mut between(&folder.0, &[] as &[&str]));
    let (_, word) = text.trim_end().split_once("--allow-git-dir ").unwrap();
    for shell in ["/bin/zsh", "/bin/bash"] {
        let script = format!("printf '%s|' {word}");
        let args: &[&str] = if shell.ends_with("zsh") {
            &["-f", "-c"]
        } else {
            &["-c"]
        };
        let result = output(Command::new(shell).args(args).arg(&script).env_clear());
        assert_eq!(result.stdout, [path.as_slice(), b"|"].concat(), "{shell}");
    }
}

type Tree = BTreeMap<PathBuf, (u32, i64, i64, Vec<u8>)>;

fn record(folder: &Path, tree: &mut Tree) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let data = fs::symlink_metadata(&path).unwrap();
        let content = if data.is_file() {
            fs::read(&path).unwrap()
        } else {
            Vec::new()
        };
        if data.is_dir() {
            record(&path, tree);
        }
        tree.insert(
            path,
            (data.mode(), data.mtime(), data.mtime_nsec(), content),
        );
    }
}

#[test]
fn a_full_session_leaves_the_repository_unchanged() {
    let (repo, place, git_dir, common) = linked();
    repo.write("edited.txt", "staged\n");
    git(&repo.0, &["add", "--all"]);
    repo.write("edited.txt", "not staged\n");
    let contents = || {
        let mut tree = Tree::new();
        record(&repo.0, &mut tree);
        record(&place.0, &mut tree);
        tree
    };
    let before = contents();
    let grants = [
        "--allow-git-dir".as_ref(),
        git_dir.as_os_str(),
        "--allow-common-git-dir".as_ref(),
        common.as_os_str(),
    ];
    for mut command in [
        between(&repo.0, &["HEAD", "INDEX"]),
        between(&repo.0, &["main", "topic", "--mode", "direct"]),
        between(&place.0.join("linked tree"), &grants),
    ] {
        let mut viewer = Viewer::open(&mut command);
        if viewer
            .scopes
            .as_array()
            .unwrap()
            .contains(&json!("diff:refresh"))
        {
            assert_eq!(viewer.refresh(), "refreshed");
        }
        for (file, _) in viewer.everything().1.values() {
            if !file["closed"].is_null() {
                viewer.detail(file["id"].as_str().unwrap(), true, 0);
            }
        }
        viewer.close();
    }
    assert!(contents() == before, "the repository changed");
}

#[test]
fn hostile_names_stay_data() {
    let folder = Folder::new();
    let root = Folder(folder.0.join("<img src=x>\u{202e}\u{1b}[2J"));
    fs::create_dir(&root.0).unwrap();
    git(&root.0, &["init", "--quiet", "-b", "main", "--template="]);
    root.write("a", "a\n");
    root.commit("first");
    let branch = "<script>alert(1)</script>\u{202e}";
    git(&root.0, &["checkout", "--quiet", "-b", branch]);
    root.write("<b>\u{1b}]0;x\u{7}.txt", "<script>alert(1)</script>\n");
    root.commit("second");
    let viewer = Viewer::open(&mut between(&root.0, &["main", branch]));
    let (text, files) = viewer.everything();
    assert_eq!(
        text,
        format!("<img src=x>\u{202e}\u{1b}[2J: main → {branch}")
    );
    assert_eq!(
        files[&hex("<b>\u{1b}]0;x\u{7}.txt")].1["hunks"][0]["rows"][0]["text"],
        "<script>alert(1)</script>"
    );
    viewer.close();
}

// A revision is bytes, and they are not printed.
#[test]
fn an_endpoint_that_is_not_text_is_an_error_without_its_bytes() {
    let repo = repository();
    for (revision, message) in [
        (
            b"bad\xff".as_slice(),
            "revision missing or unborn; name another base: between BASE",
        ),
        (
            b"bad\x1b[2J",
            "invalid or unsupported revision; use a branch, a tag, a commit ID or HEAD, and after it only steps such as ~1 or ^2; or use INDEX or WORK alone",
        ),
    ] {
        let revision = OsString::from_vec(revision.to_vec());
        assert_eq!(
            refused(&mut between(&repo.0, &[revision])),
            format!("Between: {message}\n")
        );
    }
}
