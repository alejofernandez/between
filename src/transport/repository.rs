//! Open one repository and capture its comparison, before any session exists.
use super::{Backend, Mode, RepositoryOptions, launch};
use crate::repository::personal::{self, UserEnvironment};
use crate::repository::{
    CommittedEndpoint, ComparisonMode, LayoutError, ReaderError, RepositoryGrants,
    RepositoryLayout, RepositoryReader, SnapshotComparison, SnapshotEndpoint, SnapshotOwner,
    split_steps,
};
use crate::session::{EndpointNames, RepositorySessionManager, Scope, TimeLimits};
use std::fmt::Write as _;
use std::future::Future;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Bytes of a folder or revision name in the description. Three of them, both
/// short commit IDs and the fixed text stay within the 512 bytes that the
/// browser accepts.
const NAME_LIMIT: usize = 154;

/// Said when Git may use an ignore file that Between did not look for.
pub(super) const MORE_IGNORED: &str = "Git may ignore files that this comparison shows: Between \
     does not follow includes in your Git configuration, or variables that replace it.";

/// The one error of a capture that is an end chosen by the person.
pub(super) const INTERRUPTED: &str = "interrupted before the comparison was ready";

pub(super) struct Captured {
    pub(super) owner: SnapshotOwner,
    pub(super) text: String,
    /// What the person typed for both endpoints.
    pub(super) names: EndpointNames,
    /// Whether to say `MORE_IGNORED` before the link.
    pub(super) more_ignored: bool,
}

#[cfg(feature = "tunnel")]
impl Captured {
    /// What the person who shares is told before the link.
    pub(super) fn notice(&self, review: bool) -> super::tunnel::Notice {
        let comparison = self.owner.current().comparison();
        super::tunnel::Notice {
            title: self.text.clone(),
            work: [comparison.effective_base, comparison.target].contains(&SnapshotEndpoint::Work),
            more_ignored: self.more_ignored,
            review,
        }
    }

    /// The session for a visitor, without `diff:refresh`.
    pub(super) fn shared_session(
        self,
        limits: TimeLimits,
    ) -> Result<(Backend, crate::session::Credential), crate::session::Error> {
        RepositorySessionManager::create_shared(self.owner, self.text, limits)
            .map(|(manager, ticket)| (Backend::Repository(Arc::new(manager)), ticket))
    }
}

/// Read everything the comparison needs. This can take up to 30 seconds.
pub(super) fn capture(
    options: &RepositoryOptions,
    environment: &UserEnvironment,
    cancelled: &AtomicBool,
) -> Result<Captured, String> {
    let layout = RepositoryLayout::authorize(RepositoryGrants {
        worktree: &options.repo,
        git_dir: options.git_dir.as_deref(),
        common_dir: options.common_dir.as_deref(),
    })
    .map_err(|error| layout_message(&error))?;
    let folder = layout.worktree().display_path().to_owned();
    let mut reader = RepositoryReader::new(layout).map_err(|error| reader_message(&error))?;
    let (base, target) = (options.base.as_bytes(), options.target.as_bytes());
    let mut more_ignored = false;
    // The one file outside the repository that a comparison may read. Nothing in
    // the repository can choose it, and no other comparison looks for it.
    if [base, target].contains(&b"WORK".as_slice()) {
        let found = personal::find(environment).map_err(|error| error.to_string())?;
        more_ignored = found.uncertain;
        if let Some(file) = found.file {
            reader = reader.allow_personal_ignore(file);
        }
    }
    let mode = options.mode.map(|mode| match mode {
        Mode::MergeBase => ComparisonMode::MergeBase,
        Mode::Direct => ComparisonMode::Direct,
    });
    let owner = SnapshotOwner::new(reader, base, target, mode, cancelled)
        .map_err(|error| reader_message(&error))?;
    let text = describe(&folder, base, target, owner.current().comparison());
    Ok(Captured {
        owner,
        text,
        names: EndpointNames {
            base: base.to_vec(),
            target: target.to_vec(),
        },
        more_ignored,
    })
}

/// Capture first, and call `then` only when that succeeds. So a failed capture
/// creates no session, listener or tunnel. An interruption stops the capture.
pub(super) async fn capture_then<'a, I, Fut>(
    capture: impl FnOnce(&AtomicBool) -> Result<Captured, String> + Send + 'static,
    mut interrupt: Pin<&'a mut I>,
    then: impl FnOnce(Captured, Pin<&'a mut I>) -> Fut,
) -> Result<&'static str, String>
where
    I: Future<Output = Result<(), &'static str>>,
    Fut: Future<Output = Result<&'static str, &'static str>>,
{
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    let worker = tokio::task::spawn_blocking(move || capture(&flag));
    let captured = tokio::select! {
        biased;
        signal = interrupt.as_mut() => {
            cancelled.store(true, Ordering::Relaxed);
            signal?;
            return Err(INTERRUPTED.into());
        }
        result = worker => result.map_err(|_| "comparison capture failed")??,
    };
    Ok(then(captured, interrupt).await?)
}

/// Create the ticket only after `capture` succeeds, and serve it on loopback.
pub(super) async fn run<F, Fut>(
    capture: impl FnOnce(&AtomicBool) -> Result<Captured, String> + Send + 'static,
    interrupt: impl Future<Output = Result<(), &'static str>>,
    limits: TimeLimits,
    open: bool,
    (stdout, notices): (&mut impl Write, &mut impl Write),
    opener: F,
) -> Result<&'static str, String>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), &'static str>>,
{
    tokio::pin!(interrupt);
    capture_then(capture, interrupt, |captured, interrupt| async move {
        let Captured {
            owner,
            text,
            more_ignored,
            names: _,
        } = captured;
        if more_ignored {
            writeln!(notices, "{MORE_IGNORED}").map_err(|_| "launch output failed")?;
        }
        let create = || {
            // The session keeps the last one only when an endpoint can change.
            let scopes = [
                Scope::SessionRead,
                Scope::DiffRead,
                Scope::ContextRead,
                Scope::DiffRefresh,
            ];
            RepositorySessionManager::create(owner, text, &scopes, limits)
                .map(|(manager, ticket)| (Backend::Repository(Arc::new(manager)), ticket))
        };
        launch(create, interrupt, open, stdout, opener).await
    })
    .await
}

fn layout_message(error: &LayoutError) -> String {
    let option = match error {
        LayoutError::MissingGitGrant(_) => "--allow-git-dir",
        LayoutError::MissingCommonGrant(_) => "--allow-common-git-dir",
        LayoutError::UnsupportedLayout => {
            return format!(
                "{error}; the folder must be the top folder of a worktree, not a subfolder"
            );
        }
        _ => return error.to_string(),
    };
    let Some(path) = error.required_directory() else {
        return error.to_string();
    };
    format!(
        "{error}; if you trust this location, add {option} {}",
        shell_word(path)
    )
}

fn reader_message(error: &ReaderError) -> String {
    // Hints never name a file, because names come from the repository.
    let hint = match error {
        // One error for a changed entry and for one that is never opened.
        ReaderError::Layout(LayoutError::Unavailable) => {
            "if files changed while they were read, run the command again; files with several \
             hard links, without read permission or on another volume are not supported"
        }
        ReaderError::Layout(error) => return layout_message(error),
        ReaderError::MissingRevision => "name another base: between BASE",
        ReaderError::MissingCommitId => "check it, or name another one",
        ReaderError::InvalidRevision => {
            "use a branch, a tag, a commit ID or HEAD, and after it only steps such as ~1 or ^2; \
             or use INDEX or WORK alone"
        }
        ReaderError::AmbiguousRevision => {
            "use the full name, such as refs/heads/NAME, or all 40 digits of a commit ID"
        }
        ReaderError::AmbiguousCommitId => "use more digits",
        ReaderError::MissingAncestor => "use a smaller number after ~ or ^",
        ReaderError::NonCommitRevision => "name a commit, or a tag of one",
        ReaderError::UnsupportedHistory => {
            "use commit IDs without ~ or ^, and --mode direct between two commits"
        }
        ReaderError::NestedRepository => {
            "to leave it out, ignore its folder, for example in .git/info/exclude"
        }
        ReaderError::UnmergedIndex => "resolve the conflicts first",
        ReaderError::PersonalIgnore => {
            "it is core.excludesFile of your Git configuration, or else git/ignore in ~/.config, \
             and must be a readable file of at most 64 KiB with simple patterns"
        }
        _ => return error.to_string(),
    };
    format!("{error}; {hint}")
}

/// A path from the repository as one word for zsh and bash. It cannot change
/// the terminal, and pasting it cannot run anything. `$'…'` keeps the exact
/// bytes: controls, invisible characters and invalid UTF-8 become `\xNN`.
fn shell_word(path: &Path) -> String {
    let mut word = String::new();
    let mut plain = true;
    let escape = |word: &mut String, bytes: &[u8]| {
        for byte in bytes {
            let _ = write!(word, "\\x{byte:02x}");
        }
    };
    for chunk in path.as_os_str().as_bytes().utf8_chunks() {
        for character in chunk.valid().chars() {
            plain &= character.is_ascii_alphanumeric() || "/._-+@".contains(character);
            match character {
                '\'' | '\\' => word.extend(['\\', character]),
                '"' => word.push(character),
                // The standard library also escapes everything that is not printable.
                _ if character.escape_debug().len() > 1 => {
                    escape(&mut word, character.encode_utf8(&mut [0; 4]).as_bytes());
                }
                _ => word.push(character),
            }
        }
        plain &= chunk.invalid().is_empty();
        escape(&mut word, chunk.invalid());
    }
    if plain { word } else { format!("$'{word}'") }
}

/// What the viewer shows as the title. The names are untrusted text.
fn describe(folder: &Path, base: &[u8], target: &[u8], comparison: SnapshotComparison) -> String {
    let endpoint = |name, endpoint| match endpoint {
        SnapshotEndpoint::Index => "staged changes".to_owned(),
        SnapshotEndpoint::Work => "working copy".to_owned(),
        SnapshotEndpoint::Committed(endpoint) => describe_commit(name, endpoint),
    };
    let folder = folder.file_name().unwrap_or(folder.as_os_str());
    let suffix = if comparison.effective_base == comparison.requested_base {
        ""
    } else {
        " (since they diverged)"
    };
    format!(
        "{}: {} → {}{suffix}",
        shorten(folder.as_bytes()),
        endpoint(base, comparison.requested_base),
        endpoint(target, comparison.target)
    )
}

/// The name as it was given, except that a complete ID is cut. Steps are
/// followed by the ID of the commit that they chose.
fn describe_commit(revision: &[u8], endpoint: CommittedEndpoint) -> String {
    let (mut name, steps) = split_steps(revision);
    if name.len() == 40 && name.iter().all(u8::is_ascii_hexdigit) {
        name = &name[..12];
    }
    let mut text = shorten(&[name, steps].concat());
    if !steps.is_empty() {
        let _ = write!(text, " ({:.7})", endpoint.commit.to_string());
    }
    text
}

/// Invalid UTF-8 becomes the replacement character, and a cut ends with `…`.
fn shorten(name: &[u8]) -> String {
    let mut name = String::from_utf8_lossy(name).into_owned();
    if name.len() > NAME_LIMIT {
        let mut end = NAME_LIMIT - '…'.len_utf8();
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        name.push('…');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::session_fixtures::{Repo, commit, write_ref};
    use gix_object::Kind;
    use std::{ffi::OsStr, time::Duration};

    fn captured() -> (Repo, Captured) {
        let repo = Repo::new();
        let tree = repo.write_object(Kind::Tree, b"");
        let id = commit(&repo, tree, &[], "fixture", 1);
        write_ref(&repo, "HEAD", id.to_string().as_bytes());
        let options = RepositoryOptions {
            base: "HEAD".into(),
            target: "HEAD".into(),
            repo: repo.git.parent().unwrap().to_owned(),
            mode: Some(Mode::Direct),
            git_dir: None,
            common_dir: None,
        };
        let nobody = UserEnvironment::default();
        let captured = capture(&options, &nobody, &AtomicBool::new(false)).unwrap();
        (repo, captured)
    }

    fn message(result: Result<Captured, String>) -> String {
        match result {
            Ok(_) => panic!("captured"),
            Err(message) => message,
        }
    }

    #[test]
    fn unprintable_characters_of_a_path_are_escaped() {
        let word = |bytes: &[u8]| shell_word(Path::new(OsStr::from_bytes(bytes)));
        assert_eq!(word(b"/usr/a-b_c.d+e@2"), "/usr/a-b_c.d+e@2");
        assert_eq!(word(b"/a b"), "$'/a b'");
        assert_eq!(word("/é".as_bytes()), "$'/é'");
        assert_eq!(word(b"/a\n\t\0\x7f"), r"$'/a\x0a\x09\x00\x7f'");
        assert_eq!(word(b"/\xe2\x80"), r"$'/\xe2\x80'");
        // Samples of the categories Cc, Cf, Zl and Zp.
        for code in [
            0x85, 0xad, 0x600, 0x61c, 0x6dd, 0x70f, 0x8e2, 0x180e, 0x200b, 0x200e, 0x200f, 0x2028,
            0x2029, 0x202a, 0x202e, 0x2060, 0x2066, 0x2069, 0xfeff, 0xfff9, 0xe0001, 0xe0041,
        ] {
            let character = char::from_u32(code).unwrap();
            let shown = word(format!("/{character}").as_bytes());
            assert!(shown.is_ascii() && shown.contains("\\x"), "U+{code:04X}");
        }
    }

    #[test]
    fn descriptions_always_fit() {
        let diverged = diverged();
        let text = |folder: &[u8], base: &[u8], target: &[u8]| {
            describe(Path::new(OsStr::from_bytes(folder)), base, target, diverged)
        };
        assert_eq!(
            text(b"/a/b\xffc", b"m\xfe", b"HEAD"),
            "b\u{fffd}c: m\u{fffd} → HEAD (since they diverged)"
        );
        assert_eq!(text(b"/", b"a", b"b"), "/: a → b (since they diverged)");
        for name in ["x", "é", "→", "😀"] {
            for offset in 0..4 {
                let name = "y".repeat(offset) + &name.repeat(1024);
                let long = text(name.as_bytes(), name.as_bytes(), name.as_bytes());
                assert!(long.len() <= 512 && long.matches('…').count() == 3);
                assert!(long.ends_with("… (since they diverged)"));
                let steps = name + "~1";
                let long = text(steps.as_bytes(), steps.as_bytes(), steps.as_bytes());
                assert!(long.len() <= 512 && long.matches('…').count() == 3);
                assert_eq!(long.matches("… (").count(), 2);
                assert!(long.ends_with(") (since they diverged)"));
            }
        }
        // The longest parts together. Another byte in each name would not fit.
        let steps = [&[b'x'; 1024][..], b"~1"].concat();
        let longest = text(&steps, &steps, &steps).len();
        assert!((510..=512).contains(&longest), "{longest}");
        let invalid = [&[0xff; 1000][..], b"~1"].concat();
        assert!(text(&invalid, &invalid, &invalid).len() <= 512);
        let exact = "x".repeat(NAME_LIMIT);
        assert_eq!(shorten(exact.as_bytes()), exact);
    }

    /// Two different commits with another merge base.
    fn diverged() -> SnapshotComparison {
        let repo = Repo::new();
        let tree = repo.write_object(Kind::Tree, b"");
        let root = commit(&repo, tree, &[], "root", 1);
        let base = commit(&repo, tree, &[root], "base", 1).to_string();
        let target = commit(&repo, tree, &[root], "target", 1).to_string();
        let reader = repo.open().unwrap();
        let (base, target) = (base.as_bytes(), target.as_bytes());
        let owner = SnapshotOwner::new(reader, base, target, None, &AtomicBool::new(false));
        owner.unwrap().current().comparison()
    }

    // US-046: the title tells which commit a name with steps chose.
    #[test]
    fn descriptions_show_the_chosen_commits() {
        let diverged = diverged();
        let id = |endpoint| match endpoint {
            SnapshotEndpoint::Committed(endpoint) => endpoint.commit.to_string(),
            _ => panic!("not a commit"),
        };
        let (base, target) = (id(diverged.requested_base), id(diverged.target));
        let text = |base: &str, target: &str, comparison| {
            describe(
                Path::new("/f"),
                base.as_bytes(),
                target.as_bytes(),
                comparison,
            )
        };
        let (old, new) = (&base[..7], &target[..7]);
        for (names, expected) in [
            (("HEAD~1", "HEAD"), format!("HEAD~1 ({old}) → HEAD")),
            (("a^2~3", "b^"), format!("a^2~3 ({old}) → b^ ({new})")),
            (("@~0", "@"), format!("@~0 ({old}) → @")),
            ((&base, "abcdef0"), format!("{} → abcdef0", &base[..12])),
            (
                (&format!("{base}~1"), &target.to_uppercase()),
                format!(
                    "{}~1 ({old}) → {}",
                    &base[..12],
                    &target.to_uppercase()[..12]
                ),
            ),
            // Neither of these is a complete ID.
            (
                (&base[..39], &"g".repeat(40)),
                format!("{} → {}", &base[..39], "g".repeat(40)),
            ),
        ] {
            let text = text(names.0, names.1, diverged);
            assert_eq!(text, format!("f: {expected} (since they diverged)"));
        }
        // Not when the base itself is the common ancestor.
        let ahead = SnapshotComparison {
            effective_base: diverged.requested_base,
            ..diverged
        };
        assert_eq!(text("main", "HEAD", ahead), "f: main → HEAD");
        let local = SnapshotComparison {
            target: SnapshotEndpoint::Work,
            ..ahead
        };
        assert_eq!(
            text("HEAD~1", "WORK", local),
            format!("f: HEAD~1 ({old}) → working copy")
        );
    }

    // US-060: what follows the capture, such as a tunnel, needs its success.
    #[tokio::test]
    async fn only_a_successful_capture_reaches_the_next_step() {
        let interrupt = std::pin::pin!(std::future::pending());
        let result = capture_then(
            |_| Err("synthetic failure".to_owned()),
            interrupt,
            |_, _| async { panic!("reached after a failed capture") },
        )
        .await;
        assert_eq!(result, Err("synthetic failure".to_owned()));

        let interrupt = std::pin::pin!(async { Ok(()) });
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let result = capture_then(
            move |_| {
                let _ = wait.recv_timeout(Duration::from_secs(5));
                Err("late".to_owned())
            },
            interrupt,
            |_, _| async { panic!("reached after an interruption") },
        )
        .await;
        let _ = release.send(());
        assert!(result.unwrap_err().starts_with("interrupted"));

        let (_repo, ready) = captured();
        let interrupt = std::pin::pin!(std::future::pending());
        let next = |_, _| async { Ok("next step") };
        let result = capture_then(move |_| Ok(ready), interrupt, next).await;
        assert_eq!(result, Ok("next step"));
    }

    // SR-02, SR-05: no ticket or listener exists while the capture runs.
    #[tokio::test]
    async fn nothing_is_launched_until_the_capture_succeeds() {
        let (_repo, ready) = captured();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let done = Arc::new(AtomicBool::new(false));
        let (finished, seen) = (Arc::clone(&done), Arc::clone(&done));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            release.send(()).unwrap();
        });
        let mut output = Vec::new();
        let result = run(
            move |_| {
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                finished.store(true, Ordering::SeqCst);
                Ok(ready)
            },
            std::future::pending(),
            TimeLimits::default(),
            true,
            (&mut output, &mut Vec::new()),
            |_| async move {
                assert!(seen.load(Ordering::SeqCst), "launched before the capture");
                Err("stop here")
            },
        )
        .await;
        assert_eq!(result, Err("stop here".to_owned()));
        assert!(output.is_empty());
    }

    #[tokio::test]
    async fn a_failed_capture_launches_nothing() {
        for open in [false, true] {
            let mut output = Vec::new();
            let result = run(
                |_| Err("synthetic failure".to_owned()),
                std::future::pending(),
                TimeLimits::default(),
                open,
                (&mut output, &mut Vec::new()),
                |_| async { panic!("opener reached") },
            )
            .await;
            assert_eq!(result, Err("synthetic failure".to_owned()));
            assert!(output.is_empty());
        }
    }

    // SR-09, SR-32: the interruption reaches the running worker.
    #[tokio::test]
    async fn an_interruption_cancels_a_running_capture() {
        let (started, running) = tokio::sync::oneshot::channel();
        let (report, stopped) = std::sync::mpsc::channel();
        let mut output = Vec::new();
        let result = run(
            move |cancelled| {
                started.send(()).unwrap();
                let limit = std::time::Instant::now() + Duration::from_secs(5);
                while !cancelled.load(Ordering::Relaxed) && std::time::Instant::now() < limit {
                    std::thread::yield_now();
                }
                report.send(cancelled.load(Ordering::Relaxed)).unwrap();
                Err("cancelled".to_owned())
            },
            async {
                running.await.unwrap();
                Ok(())
            },
            TimeLimits::default(),
            false,
            (&mut output, &mut Vec::new()),
            |_| async { panic!("opener reached") },
        )
        .await;
        assert_eq!(
            result,
            Err("interrupted before the comparison was ready".to_owned())
        );
        assert!(output.is_empty());
        assert!(stopped.recv_timeout(Duration::from_secs(6)).unwrap());
    }

    /// A terminal whose text can be seen while a writer to it is in use.
    #[derive(Clone, Default)]
    struct Terminal(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

    impl Write for Terminal {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    // US-071, SR-39: said before the link, and only when it is true.
    #[tokio::test]
    async fn the_terminal_says_before_the_link_that_git_may_ignore_more() {
        for (more_ignored, expected) in
            [(false, String::new()), (true, format!("{MORE_IGNORED}\n"))]
        {
            let (_repo, ready) = captured();
            let ready = Captured {
                more_ignored,
                ..ready
            };
            let (mut output, notices) = (Vec::new(), Terminal::default());
            let result = run(
                move |_| Ok(ready),
                std::future::pending(),
                TimeLimits::default(),
                true,
                (&mut output, &mut notices.clone()),
                |_| {
                    let said = *notices.0.borrow() == expected.as_bytes();
                    async move { Err(if said { "said" } else { "not said" }) }
                },
            )
            .await;
            assert_eq!(result, Err("said".to_owned()));
            assert_eq!(*notices.0.borrow(), expected.as_bytes());
            assert!(output.is_empty());
        }
    }

    #[test]
    fn a_cancelled_capture_ends_with_an_error() {
        let (repo, _) = captured();
        let options = RepositoryOptions {
            base: "HEAD".into(),
            target: "HEAD".into(),
            repo: repo.git.parent().unwrap().to_owned(),
            mode: None,
            git_dir: None,
            common_dir: None,
        };
        assert_eq!(
            message(capture(
                &options,
                &UserEnvironment::default(),
                &AtomicBool::new(true)
            )),
            "repository read cancelled"
        );
    }
}
