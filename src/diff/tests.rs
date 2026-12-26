use super::*;
use crate::repository::{
    SnapshotOwner,
    session_fixtures::{Repo, index},
};
use gix_object::Kind;

#[test]
fn creates_changed_manifest_from_snapshot() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"old\n");
    std::fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, blob, b"file", 0, None)], b""),
    )
    .unwrap();
    std::fs::write(repo.git.parent().unwrap().join("file"), b"new\n").unwrap();
    let cancelled = AtomicBool::new(false);
    let owner =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancelled).unwrap();
    let manifest = DiffManifest::new(owner.current(), &cancelled).unwrap();
    assert_eq!(manifest.generation(), 1);
    assert_eq!(manifest.changes().len(), 1);
    assert_eq!(manifest.changes()[0].kind(), FileChangeKind::Modified);
    let FileDetail::Text(hunks) = manifest.detail(0, &cancelled).unwrap() else {
        panic!("expected text")
    };
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].old, LineRange { start: 1, count: 1 });
    assert_eq!(hunks[0].new, LineRange { start: 1, count: 1 });
    assert_eq!(hunks[0].lines.len(), 2);
}

use crate::repository::{ComparisonMode, session_fixtures::commit};

fn tree(repo: &Repo, entries: &[(u32, &[u8], ObjectId)]) -> ObjectId {
    let mut bytes = Vec::new();
    for (mode, name, id) in entries {
        bytes.extend(format!("{mode:o} ").as_bytes());
        bytes.extend_from_slice(name);
        bytes.push(0);
        bytes.extend_from_slice(id.as_bytes());
    }
    repo.write_object(Kind::Tree, &bytes)
}

fn capture(
    repo: &Repo,
    old: &[(u32, &[u8], ObjectId)],
    new: &[(u32, &[u8], ObjectId)],
) -> SnapshotOwner {
    let base = commit(repo, tree(repo, old), &[], "base", 1);
    let target = commit(repo, tree(repo, new), &[base], "target", 2);
    SnapshotOwner::new(
        repo.open().unwrap(),
        base.to_string().as_bytes(),
        target.to_string().as_bytes(),
        Some(ComparisonMode::Direct),
        &AtomicBool::new(false),
    )
    .unwrap()
}

type Expected<'a> = (FileChangeKind, Option<&'a [u8]>, Option<&'a [u8]>);

fn changed_paths<'a>(manifest: &DiffManifest<'a>) -> Vec<Expected<'a>> {
    manifest
        .changes()
        .iter()
        .map(|change| {
            (
                change.kind(),
                change.base().map(CapturedEntry::path),
                change.target().map(CapturedEntry::path),
            )
        })
        .collect()
}

// A manifest has only changes, with exact unique pairs inferred after
// same-path comparison. Non-UTF8 names remain raw and the display keys sort.
#[test]
fn manifest_orders_changes_and_unique_compatible_renames() {
    use FileChangeKind::*;
    let repo = Repo::new();
    let ambiguous = repo.write_object(Kind::Blob, b"ambiguous old");
    let ambiguous_new = repo.write_object(Kind::Blob, b"ambiguous new");
    let old = repo.write_object(Kind::Blob, b"old content");
    let new = repo.write_object(Kind::Blob, b"new content");
    let mode = repo.write_object(Kind::Blob, b"same mode bytes");
    let rename = repo.write_object(Kind::Blob, b"private rename fixture");
    let link_rename = repo.write_object(Kind::Blob, b"link target fixture");
    let incompatible = repo.write_object(Kind::Blob, b"different family");
    let gitlink_rename = ObjectId::from_hex(b"3333333333333333333333333333333333333333").unwrap();
    let same = repo.write_object(Kind::Blob, b"same-path fixture");
    let nested = tree(&repo, &[(0o100644, b"child", new)]);
    let owner = capture(
        &repo,
        &[
            (0o100644, b"amb-a", ambiguous),
            (0o100644, b"amb-b", ambiguous),
            (0o100644, b"amb-one", ambiguous_new),
            (0o100644, b"change", old),
            (0o100644, b"dir", old),
            (0o120000, b"incompatible-old", incompatible),
            (0o100644, b"mode", mode),
            (0o160000, b"old-gitlink", gitlink_rename),
            (0o120000, b"old-link", link_rename),
            (0o100644, b"old-rename", rename),
            (0o100644, b"raw\xff", old),
            (0o100644, b"same", same),
            (0o100644, b"same-other-old", same),
            (0o120000, b"type", mode),
        ],
        &[
            (0o100644, b"amb-new", ambiguous),
            (0o100644, b"amb-two-a", ambiguous_new),
            (0o100644, b"amb-two-b", ambiguous_new),
            (0o100644, b"change", new),
            (0o40000, b"dir", nested),
            (0o100644, b"incompatible-new", incompatible),
            (0o100755, b"mode", mode),
            (0o160000, b"new-gitlink", gitlink_rename),
            (0o120000, b"new-link", link_rename),
            (0o100755, b"new-rename", rename),
            (0o100644, b"raw\xff", new),
            (0o100644, b"same", same),
            (0o100644, b"same-other-new", same),
            (0o100644, b"type", mode),
        ],
    );
    let cancelled = AtomicBool::new(false);
    let manifest = DiffManifest::new(owner.current(), &cancelled).unwrap();
    let expected: Vec<Expected<'_>> = vec![
        (Deleted, Some(b"amb-a"), None),
        (Deleted, Some(b"amb-b"), None),
        (Added, None, Some(b"amb-new")),
        (Deleted, Some(b"amb-one"), None),
        (Added, None, Some(b"amb-two-a")),
        (Added, None, Some(b"amb-two-b")),
        (Modified, Some(b"change"), Some(b"change")),
        (Deleted, Some(b"dir"), None),
        (Added, None, Some(b"dir/child")),
        (Added, None, Some(b"incompatible-new")),
        (Deleted, Some(b"incompatible-old"), None),
        (Modified, Some(b"mode"), Some(b"mode")),
        (Renamed, Some(b"old-gitlink"), Some(b"new-gitlink")),
        (Renamed, Some(b"old-link"), Some(b"new-link")),
        (Renamed, Some(b"old-rename"), Some(b"new-rename")),
        (Modified, Some(b"raw\xff"), Some(b"raw\xff")),
        (Renamed, Some(b"same-other-old"), Some(b"same-other-new")),
        (TypeChanged, Some(b"type"), Some(b"type")),
    ];
    assert_eq!(changed_paths(&manifest), expected);
    assert!(manifest.changes()[11].mode_changed());
    assert!(!manifest.changes()[11].content_changed());
    assert!(manifest.changes()[14].mode_changed());
    assert_eq!(manifest.changes()[14].base().unwrap().id(), rename);
    assert_eq!(manifest.changes()[14].target().unwrap().id(), rename);
    assert!(matches!(
        manifest.detail(14, &cancelled).unwrap(),
        FileDetail::MetadataOnly
    ));
    assert!(
        matches!(manifest.detail(12,&cancelled).unwrap(), FileDetail::Gitlink { base:Some(a), target:Some(b) } if a == gitlink_rename && b == gitlink_rename)
    );
    assert!(
        matches!(manifest.detail(13,&cancelled).unwrap(), FileDetail::Symlink { base:Some(a), target:Some(b) } if a == b"link target fixture" && b == a)
    );
    assert!(matches!(
        manifest.detail(17, &cancelled).unwrap(),
        FileDetail::TypeChanged
    ));
    assert_eq!(
        changed_paths(&DiffManifest::new(owner.current(), &cancelled).unwrap()),
        expected
    );
    assert_eq!(
        manifest.detail(99, &cancelled).unwrap_err(),
        DiffError::UnknownFile
    );
    let debug = format!(
        "{manifest:?} {:?} {:?} {:?}",
        manifest.changes()[14],
        manifest.detail(12, &cancelled),
        manifest.detail(13, &cancelled)
    );
    for value in [
        "rename fixture",
        "old-rename",
        "new-link",
        "link target fixture",
        &rename.to_string(),
        &gitlink_rename.to_string(),
    ] {
        assert!(!debug.contains(value));
    }
}

// SR-23, SR-28, T-09: data stays byte-exact and non-text content has explicit kinds.
#[test]
fn detail_distinguishes_binary_empty_text_and_link_metadata() {
    let repo = Repo::new();
    let plain = repo.write_object(Kind::Blob, b"old\n");
    let invalid = repo.write_object(Kind::Blob, b"bad\xff");
    let nul = repo.write_object(Kind::Blob, b"valid\0text");
    let hostile = "<script>alert(1)</script>\r\n\x1b[31m\u{202e}".as_bytes();
    let text = repo.write_object(Kind::Blob, hostile);
    let empty = repo.write_object(Kind::Blob, b"");
    let link = repo.write_object(Kind::Blob, b"../absolute-target-fixture");
    let gitlink = ObjectId::from_hex(b"4444444444444444444444444444444444444444").unwrap();
    let owner = capture(
        &repo,
        &[
            (0o100644, b"bin-invalid", plain),
            (0o100644, b"bin-nul", plain),
            (0o100644, b"deleted-empty", empty),
            (0o100644, b"mode", plain),
            (0o100644, b"text", plain),
        ],
        &[
            (0o100644, b"added-empty", empty),
            (0o100644, b"bin-invalid", invalid),
            (0o100644, b"bin-nul", nul),
            (0o120000, b"link", link),
            (0o100755, b"mode", plain),
            (0o160000, b"submodule", gitlink),
            (0o100644, b"text", text),
        ],
    );
    let cancel = AtomicBool::new(false);
    let manifest = DiffManifest::new(owner.current(), &cancel).unwrap();
    // The empty object appears on both unmatched sides and is an exact rename.
    assert_eq!(manifest.changes()[0].kind(), FileChangeKind::Renamed);
    assert!(matches!(
        manifest.detail(0, &cancel).unwrap(),
        FileDetail::MetadataOnly
    ));
    assert!(matches!(
        manifest.detail(1, &cancel).unwrap(),
        FileDetail::Binary {
            base_bytes: Some(4),
            target_bytes: Some(4)
        }
    ));
    assert!(matches!(
        manifest.detail(2, &cancel).unwrap(),
        FileDetail::Binary {
            base_bytes: Some(4),
            target_bytes: Some(10)
        }
    ));
    assert!(
        matches!(manifest.detail(3,&cancel).unwrap(), FileDetail::Symlink {base:None,target:Some(b)} if b == b"../absolute-target-fixture")
    );
    assert!(matches!(
        manifest.detail(4, &cancel).unwrap(),
        FileDetail::MetadataOnly
    ));
    assert!(
        matches!(manifest.detail(5,&cancel).unwrap(), FileDetail::Gitlink {base:None,target:Some(id)} if id==gitlink)
    );
    let FileDetail::Text(hunks) = manifest.detail(6, &cancel).unwrap() else {
        panic!("expected text")
    };
    let added: Vec<_> = hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .filter(|row| row.kind == LineKind::Addition)
        .flat_map(|row| row.bytes.iter().copied())
        .collect();
    assert_eq!(added, hostile);
    assert!(!format!("{hunks:?}").contains("<script>"));
    let added_empty = capture(&repo, &[], &[(0o100644, b"empty", empty)]);
    let manifest = DiffManifest::new(added_empty.current(), &cancel).unwrap();
    assert_eq!(manifest.changes()[0].kind(), FileChangeKind::Added);
    assert!(
        matches!(manifest.detail(0,&cancel).unwrap(), FileDetail::Text(hunks) if hunks.is_empty())
    );
    let deleted_empty = capture(&repo, &[(0o100644, b"empty", empty)], &[]);
    let manifest = DiffManifest::new(deleted_empty.current(), &cancel).unwrap();
    assert_eq!(manifest.changes()[0].kind(), FileChangeKind::Deleted);
    assert!(
        matches!(manifest.detail(0,&cancel).unwrap(), FileDetail::Text(hunks) if hunks.is_empty())
    );
}

// SR-31, SR-32: manifest failure is explicit; a limited detail cannot deprive
// the consumer of the complete manifest or another file's bounded detail.
#[test]
fn manifest_and_file_errors_keep_snapshot_available() {
    let repo = Repo::new();
    let first = repo.write_object(Kind::Blob, b"first\n");
    let second = repo.write_object(Kind::Blob, b"second\n");
    let owner = capture(
        &repo,
        &[],
        &[(0o100644, b"a", first), (0o100644, b"b", second)],
    );
    let cancel = AtomicBool::new(false);
    let defaults = Limits::default();
    for (limits, expected) in [
        (
            Limits {
                entries: 1,
                ..defaults
            },
            DiffLimit::Entries,
        ),
        (
            Limits {
                path_bytes: 1,
                ..defaults
            },
            DiffLimit::PathBytes,
        ),
    ] {
        let mut budget = Budget::new(&cancel);
        budget.remaining = limits;
        assert_eq!(
            DiffManifest::build(owner.current(), &mut budget).unwrap_err(),
            DiffError::LimitExceeded(expected)
        );
    }
    let mut expired = Budget::new(&cancel);
    expired.deadline = Instant::now();
    assert_eq!(
        DiffManifest::build(owner.current(), &mut expired).unwrap_err(),
        DiffError::DeadlineExceeded
    );
    let manifest = DiffManifest::new(owner.current(), &cancel).unwrap();
    for (limits, expected) in [
        (
            Limits {
                file_bytes: 5,
                ..defaults
            },
            DiffLimit::InputBytes,
        ),
        (
            Limits {
                output_bytes: 5,
                ..defaults
            },
            DiffLimit::OutputBytes,
        ),
    ] {
        let mut budget = Budget::new(&cancel);
        budget.remaining = limits;
        assert_eq!(
            manifest.changes()[0].detail(&mut budget).unwrap_err(),
            DiffError::LimitExceeded(expected)
        );
        assert_eq!(manifest.changes().len(), 2);
        assert!(
            matches!(manifest.detail(1,&cancel).unwrap(), FileDetail::Text(hunks) if hunks.len()==1)
        );
    }
    cancel.store(true, AtomicOrdering::Relaxed);
    assert_eq!(
        DiffManifest::new(owner.current(), &cancel).unwrap_err(),
        DiffError::Cancelled
    );
    assert_eq!(
        manifest.detail(0, &cancel).unwrap_err(),
        DiffError::Cancelled
    );
}

#[test]
fn manifest_generation_follows_owner_refresh() {
    let repo = Repo::new();
    let blob = repo.write_object(Kind::Blob, b"initial\n");
    std::fs::write(
        repo.git.join("index"),
        index(2, &[(0o100644, blob, b"file", 0, None)], b""),
    )
    .unwrap();
    let path = repo.git.parent().unwrap().join("file");
    std::fs::write(&path, b"first\n").unwrap();
    let cancel = AtomicBool::new(false);
    let mut owner =
        SnapshotOwner::new(repo.open().unwrap(), b"INDEX", b"WORK", None, &cancel).unwrap();
    {
        let manifest = DiffManifest::new(owner.current(), &cancel).unwrap();
        std::fs::write(&path, b"second\n").unwrap();
        assert_eq!(manifest.generation(), 1);
        assert_eq!(
            manifest.changes()[0].target().unwrap().bytes(),
            Some(b"first\n".as_slice())
        );
    }
    assert_eq!(owner.refresh(1, &cancel), Ok(2));
    let manifest = DiffManifest::new(owner.current(), &cancel).unwrap();
    assert_eq!(manifest.generation(), 2);
    assert_eq!(
        manifest.changes()[0].target().unwrap().bytes(),
        Some(b"second\n".as_slice())
    );
}

#[test]
fn symlink_detail_counts_both_referenced_targets() {
    let repo = Repo::new();
    let old = repo.write_object(Kind::Blob, b"old-target");
    let new = repo.write_object(Kind::Blob, b"new-target");
    let owner = capture(
        &repo,
        &[(0o120000, b"link", old)],
        &[(0o120000, b"link", new)],
    );
    let cancel = AtomicBool::new(false);
    let manifest = DiffManifest::new(owner.current(), &cancel).unwrap();
    let mut budget = Budget::new(&cancel);
    budget.remaining.output_bytes = 19;
    assert_eq!(
        manifest.changes()[0].detail(&mut budget).unwrap_err(),
        DiffError::LimitExceeded(DiffLimit::OutputBytes)
    );
    let mut budget = Budget::new(&cancel);
    budget.remaining.output_bytes = 20;
    assert!(
        matches!(manifest.changes()[0].detail(&mut budget).unwrap(), FileDetail::Symlink { base:Some(a), target:Some(b) } if a == b"old-target" && b == b"new-target")
    );
    assert_eq!(budget.remaining.output_bytes, 0);
}

fn listed(path: &[u8], id: u8, kind: CapturedEntryKind, size: u64) -> CapturedEntry {
    let id = ObjectId::from_bytes_or_panic(&[id; 20]);
    let mut entry = CapturedEntry::synthetic(path, id, kind, None);
    entry.set_size(size);
    entry
}

/// The only change between two sides: its kind, reason and whether it can open.
fn only_change(
    base: Option<CapturedEntry>,
    target: Option<CapturedEntry>,
) -> (FileChangeKind, Option<ClosedReason>, bool) {
    let (base, target): (Vec<_>, Vec<_>) =
        (base.into_iter().collect(), target.into_iter().collect());
    let cancelled = AtomicBool::new(false);
    let manifest = DiffManifest::from_entries(1, &base, &target, &cancelled).unwrap();
    assert_eq!(manifest.changes().len(), 1);
    let change = &manifest.changes()[0];
    (change.kind(), change.closed(), change.openable())
}

// ADR 0022, T-14: only these exact names close a file.
#[test]
fn lockfiles_are_closed_by_their_exact_base_name() {
    use CapturedEntryKind::*;
    const NAMES: [&str; 25] = [
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lock",
        "bun.lockb",
        "deno.lock",
        "Cargo.lock",
        "Gemfile.lock",
        "poetry.lock",
        "Pipfile.lock",
        "uv.lock",
        "pdm.lock",
        "pixi.lock",
        "composer.lock",
        "go.sum",
        "mix.lock",
        "pubspec.lock",
        "Podfile.lock",
        "Package.resolved",
        "flake.lock",
        "packages.lock.json",
        "gradle.lockfile",
        ".terraform.lock.hcl",
        "MODULE.bazel.lock",
    ];
    let reason = |path: &str, kind| {
        let file = |id| Some(listed(path.as_bytes(), id, kind, 1));
        let (_, modified, _) = only_change(file(1), file(2));
        assert_eq!(only_change(None, file(2)).1, modified, "added {path}");
        assert_eq!(only_change(file(1), None).1, modified, "deleted {path}");
        modified
    };
    for name in NAMES {
        for path in [name.to_owned(), format!("a/b/{name}")] {
            for kind in [Regular, Executable] {
                assert_eq!(reason(&path, kind), Some(ClosedReason::Lockfile), "{path}");
            }
            for kind in [Symlink, Gitlink] {
                assert_eq!(reason(&path, kind), None, "{path}");
            }
        }
        let swapped: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        for path in [
            swapped,
            format!("{name}.txt"),
            format!("x{name}"),
            format!("{name} "),
            format!("{name}/file"),
            name[1..].to_owned(),
        ] {
            assert_eq!(reason(&path, Regular), None, "{path}");
        }
    }
    let raw = listed(b"yarn\xff.lock", 1, Regular, 1);
    assert_eq!(only_change(None, Some(raw)).1, None);
}

// Exact boundaries, and the first reason that applies.
#[test]
fn large_and_deferred_files_are_closed_in_order_of_precedence() {
    use CapturedEntryKind::*;
    let limit = 512 * 1024;
    let file = |id, size| Some(listed(b"file", id, Regular, size));
    let closed = |base, target| only_change(base, target).1;
    assert_eq!(closed(file(1, limit), file(2, limit)), None);
    for (old, new) in [(limit + 1, 1), (1, limit + 1)] {
        assert_eq!(
            closed(file(1, old), file(2, new)),
            Some(ClosedReason::Large)
        );
    }
    assert_eq!(closed(None, file(2, limit + 1)), Some(ClosedReason::Large));
    assert_eq!(closed(file(1, limit + 1), None), Some(ClosedReason::Large));
    let link = Some(listed(b"file", 1, Symlink, limit + 1));
    assert_eq!(closed(None, link), Some(ClosedReason::Large));

    let deferred = |path: &[u8], id, size| {
        let mut entry = listed(path, id, Regular, size);
        entry.defer();
        Some(entry)
    };
    let reason = Some(ClosedReason::Deferred);
    assert_eq!(closed(file(1, 1), deferred(b"file", 2, 1)), reason);
    assert_eq!(closed(deferred(b"file", 1, 1), file(2, 1)), reason);
    let large = closed(deferred(b"file", 1, 1), file(2, limit + 1));
    assert_eq!(large, Some(ClosedReason::Large));
    let lockfile = closed(None, deferred(b"go.sum", 1, limit + 1));
    assert_eq!(lockfile, Some(ClosedReason::Lockfile));

    let openable = |old, new| only_change(file(1, old), file(2, new)).2;
    let limit = 4 * 1024 * 1024;
    assert!(openable(limit, limit));
    assert!(!openable(limit + 1, 1) && !openable(1, limit + 1));
}

// A result that needs no content is never closed.
#[test]
fn changes_without_content_are_never_closed() {
    use CapturedEntryKind::*;
    let huge = 64 * 1024 * 1024;
    let file = |path: &[u8], id, kind| {
        let mut entry = listed(path, id, kind, huge);
        entry.defer();
        Some(entry)
    };
    for (base, target, kind) in [
        (
            file(b"yarn.lock", 1, Regular),
            file(b"yarn.lock", 1, Executable),
            FileChangeKind::Modified,
        ),
        (
            file(b"yarn.lock", 1, Regular),
            file(b"a/yarn.lock", 1, Regular),
            FileChangeKind::Renamed,
        ),
        (
            file(b"yarn.lock", 1, Regular),
            file(b"yarn.lock", 2, Symlink),
            FileChangeKind::TypeChanged,
        ),
        (
            file(b"yarn.lock", 1, Gitlink),
            file(b"yarn.lock", 2, Gitlink),
            FileChangeKind::Modified,
        ),
    ] {
        let (actual, closed, _) = only_change(base, target);
        assert_eq!((actual, closed), (kind, None));
    }
}

// SR-32: a request can shorten the deadline of a diff, never extend it.
#[test]
fn detail_observes_the_request_deadline() {
    let kind = CapturedEntryKind::Regular;
    let id = ObjectId::from_bytes_or_panic(&[1; 20]);
    let target = [CapturedEntry::synthetic(b"file", id, kind, Some(b"text\n"))];
    let cancelled = AtomicBool::new(false);
    let manifest = DiffManifest::from_entries(1, &[], &target, &cancelled).unwrap();
    let detail = |deadline| manifest.changes()[0].detail_by(deadline, &cancelled);
    let now = Instant::now();
    assert!(detail(now + Duration::from_secs(60)).is_ok());
    assert_eq!(detail(now).unwrap_err(), DiffError::DeadlineExceeded);
}

// US-039: only cancellation ends the request. Any other end of the budget
// leaves the diff without an outline.
#[test]
fn an_outline_that_does_not_fit_the_budget_is_left_out() {
    let entry = |path: &[u8], id: u8, bytes: &[u8]| {
        let id = ObjectId::from_bytes_or_panic(&[id; 20]);
        [CapturedEntry::synthetic(
            path,
            id,
            CapturedEntryKind::Regular,
            Some(bytes),
        )]
    };
    let new = b"fn a() {}\n".repeat(200);
    let listed = |old: &[CapturedEntry], new: &[CapturedEntry], spend: fn(&mut Budget<'_>)| {
        let cancelled = AtomicBool::new(false);
        let manifest = DiffManifest::from_entries(1, old, new, &cancelled).unwrap();
        let change = &manifest.changes()[0];
        let mut budget = Budget::new(&cancelled);
        let FileDetail::Text(hunks) = change.detail(&mut budget).unwrap() else {
            panic!("expected text")
        };
        spend(&mut budget);
        change
            .outline(&hunks, &mut budget)
            .map(|outline| outline.is_some())
    };
    let old = entry(b"a.rs", 1, b"");
    let one = entry(b"a.rs", 2, b"fn a() {}\n");
    let many = entry(b"a.rs", 2, &new);
    assert_eq!(listed(&old, &one, |_| {}), Ok(true));
    assert_eq!(listed(&old, &one, |b| b.remaining.work = 5), Ok(false));
    assert_eq!(
        listed(&old, &many, |b| b.deadline = Instant::now()),
        Ok(false)
    );
    static CANCELLED: AtomicBool = AtomicBool::new(true);
    assert_eq!(
        listed(&old, &many, |b| b.cancelled = &CANCELLED),
        Err(DiffError::Cancelled)
    );
}
