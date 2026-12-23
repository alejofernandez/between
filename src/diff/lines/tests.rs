use super::*;
use crate::diff::Limits;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

fn budget(cancelled: &AtomicBool) -> Budget<'_> {
    Budget::new(cancelled)
}

fn hunks<'a>(old: &'a [u8], new: &'a [u8]) -> Vec<Hunk<'a>> {
    diff(old, new, &mut budget(&AtomicBool::new(false))).unwrap()
}

// Rebuild the updated stream from the input and the actual hunk ranges and
// rows. Check both raw bytes and one-based positions for every emitted row.
fn reconstruct(old: &[u8], new: &[u8], hunks: &[Hunk<'_>]) -> usize {
    let old: Vec<_> = old.split_inclusive(|&byte| byte == b'\n').collect();
    let new: Vec<_> = new.split_inclusive(|&byte| byte == b'\n').collect();
    let mut rebuilt = Vec::new();
    let mut old_pos = 0;
    let mut new_pos = 0;
    let mut edits = 0;
    for hunk in hunks {
        let old_start = hunk.old.start - usize::from(hunk.old.count > 0);
        let new_start = hunk.new.start - usize::from(hunk.new.count > 0);
        assert!(old_start >= old_pos);
        rebuilt.extend_from_slice(&old[old_pos..old_start]);
        new_pos += old_start - old_pos;
        old_pos = old_start;
        assert_eq!(new_pos, new_start);
        for row in &hunk.lines {
            match row.kind {
                LineKind::Context => {
                    assert_eq!(row.old_line, Some(old_pos + 1));
                    assert_eq!(row.new_line, Some(new_pos + 1));
                    assert_eq!(row.bytes, old[old_pos]);
                    assert_eq!(row.bytes, new[new_pos]);
                    rebuilt.push(row.bytes);
                    old_pos += 1;
                    new_pos += 1;
                }
                LineKind::Deletion => {
                    edits += 1;
                    assert_eq!(row.old_line, Some(old_pos + 1));
                    assert_eq!(row.new_line, None);
                    assert_eq!(row.bytes, old[old_pos]);
                    old_pos += 1;
                }
                LineKind::Addition => {
                    edits += 1;
                    assert_eq!(row.old_line, None);
                    assert_eq!(row.new_line, Some(new_pos + 1));
                    assert_eq!(row.bytes, new[new_pos]);
                    rebuilt.push(row.bytes);
                    new_pos += 1;
                }
            }
        }
        assert_eq!(old_pos - old_start, hunk.old.count);
        assert_eq!(new_pos - new_start, hunk.new.count);
        assert!(hunk.lines.iter().any(|row| row.kind != LineKind::Context));
    }
    rebuilt.extend_from_slice(&old[old_pos..]);
    assert_eq!(rebuilt, new);
    edits
}

// Independent, small-only dynamic programming reference for minimum edit count.
fn distance(old: &[u8], new: &[u8]) -> usize {
    let old: Vec<_> = old.split_inclusive(|&byte| byte == b'\n').collect();
    let new: Vec<_> = new.split_inclusive(|&byte| byte == b'\n').collect();
    let mut previous: Vec<usize> = (0..=new.len()).collect();
    for (i, old) in old.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, new) in new.iter().enumerate() {
            current.push(if old == new {
                previous[j]
            } else {
                (previous[j + 1] + 1).min(current[j] + 1)
            });
        }
        previous = current;
    }
    previous[new.len()]
}

#[test]
fn exhaustive_small_sequences_reconstruct_and_are_optimal() {
    let sequences: Vec<Vec<u8>> = (0..=5)
        .flat_map(|len| {
            (0..1 << len).map(move |mask| {
                (0..len)
                    .flat_map(|i| [if (mask >> i) & 1 == 0 { b'a' } else { b'b' }, b'\n'])
                    .collect()
            })
        })
        .collect();
    for old in &sequences {
        for new in &sequences {
            let first = hunks(old, new);
            let second = hunks(old, new);
            assert_eq!(reconstruct(old, new, &first), distance(old, new));
            // Compare all rows as data, including repeated-line tie choices.
            assert_eq!(first.len(), second.len());
            for (a, b) in first.iter().zip(&second) {
                assert_eq!(a.old, b.old);
                assert_eq!(a.new, b.new);
                assert_eq!(a.lines.len(), b.lines.len());
                for (a, b) in a.lines.iter().zip(&b.lines) {
                    assert_eq!(
                        (a.kind, a.bytes, a.old_line, a.new_line),
                        (b.kind, b.bytes, b.old_line, b.new_line)
                    );
                }
            }
        }
    }
}

#[test]
fn empty_and_boundary_ranges_preserve_line_endings() {
    let added = hunks(b"", b"one\r\ntwo");
    assert_eq!(added[0].old, LineRange { start: 0, count: 0 });
    assert_eq!(added[0].new, LineRange { start: 1, count: 2 });
    assert_eq!(added[0].lines[0].bytes, b"one\r\n");
    assert_eq!(added[0].lines[1].bytes, b"two");
    assert_eq!(reconstruct(b"", b"one\r\ntwo", &added), 2);
    let deleted = hunks(b"one\r\ntwo", b"");
    assert_eq!(deleted[0].old, LineRange { start: 1, count: 2 });
    assert_eq!(deleted[0].new, LineRange { start: 0, count: 0 });
    assert_eq!(reconstruct(b"one\r\ntwo", b"", &deleted), 2);
    assert!(hunks(b"", b"").is_empty());
    for (old, new) in [
        (b"a\n".as_slice(), b"a\r\n".as_slice()),
        (b"a\n", b"a"),
        (b"a", b"a\n"),
        (b"a\nb\n", b"before\na\nb\nafter\n"),
    ] {
        let h = hunks(old, new);
        assert_eq!(reconstruct(old, new, &h), distance(old, new));
    }
}

#[test]
fn context_touching_ranges_merge_and_distant_ranges_split() {
    // Changes surround 6 unchanged lines (touching), then 7 unchanged lines (separate).
    let old = b"A\n1\n2\n3\n4\n5\n6\nB\n7\n8\n9\n10\n11\n12\n13\nC\n14\n15\n16\n17\n";
    let new = b"a\n1\n2\n3\n4\n5\n6\nb\n7\n8\n9\n10\n11\n12\n13\nc\n14\n15\n16\n17\n";
    let result = hunks(old, new);
    assert_eq!(result.len(), 2);
    assert_eq!(
        result[0].old,
        LineRange {
            start: 1,
            count: 11
        }
    );
    assert_eq!(
        result[0].new,
        LineRange {
            start: 1,
            count: 11
        }
    );
    assert_eq!(
        result[1].old,
        LineRange {
            start: 13,
            count: 7
        }
    );
    assert_eq!(
        result[1].new,
        LineRange {
            start: 13,
            count: 7
        }
    );
    assert_eq!(reconstruct(old, new, &result), 6);
    for gap in [0, 1, 5, 6, 7] {
        let middle = b"x\n".repeat(gap);
        let old = [b"A\n".as_slice(), &middle, b"B\n"].concat();
        let new = [b"a\n".as_slice(), &middle, b"b\n"].concat();
        let result = hunks(&old, &new);
        assert_eq!(result.len(), if gap <= 6 { 1 } else { 2 });
        assert_eq!(reconstruct(&old, &new, &result), 4);
    }
}

#[test]
fn large_pure_changes_and_large_insertions_need_no_trace() {
    let content = b"line\n".repeat(8000);
    let cancel = AtomicBool::new(false);
    for (old, new) in [
        (b"".as_slice(), content.as_slice()),
        (content.as_slice(), b"".as_slice()),
    ] {
        let mut limits = budget(&cancel);
        limits.remaining.trace_cells = 0;
        let result = diff(old, new, &mut limits).unwrap();
        assert_eq!(reconstruct(old, new, &result), 8000);
        assert_eq!(result[0].lines.len(), 8000);
    }
    let old = b"start\nend\n";
    let new = [b"start\n".as_slice(), &content, b"end\n"].concat();
    let mut limits = budget(&cancel);
    limits.remaining.trace_cells = 0;
    let result = diff(old, &new, &mut limits).unwrap();
    assert_eq!(reconstruct(old, &new, &result), 8000);
    assert_eq!(result[0].lines.len(), 8002);
}

#[test]
fn large_mostly_unchanged_files_use_small_trace() {
    let head = b"prefix\n".repeat(5000);
    let tail = b"suffix\n".repeat(5000);
    let old = [&head[..], b"old\n", &tail].concat();
    let new = [&head[..], b"new\n", &tail].concat();
    let cancel = AtomicBool::new(false);
    let mut limits = budget(&cancel);
    limits.remaining.trace_cells = 6;
    let result = diff(&old, &new, &mut limits).unwrap();
    assert_eq!(reconstruct(&old, &new, &result), 2);
    assert_eq!(limits.remaining.trace_cells, 0);
    assert_eq!(
        result[0].old,
        LineRange {
            start: 4998,
            count: 7
        }
    );
}

#[test]
fn exact_limits_and_deadline_fail_closed() {
    let cancel = AtomicBool::new(false);
    let old = b"one\n";
    let new = b"two\n";
    let mut measured = budget(&cancel);
    diff(old, new, &mut measured).unwrap();
    let defaults = Limits::default();
    let steps = defaults.work - measured.remaining.work;
    let exact = Limits {
        input_lines: 2,
        work: steps,
        trace_cells: 6,
        output_rows: 2,
        hunks: 1,
        output_bytes: 8,
        ..defaults
    };
    let mut b = budget(&cancel);
    b.remaining = exact;
    assert!(diff(old, new, &mut b).is_ok());
    for (reduced, expected) in [
        (
            Limits {
                input_lines: 1,
                ..exact
            },
            DiffLimit::InputLines,
        ),
        (
            Limits {
                work: steps - 1,
                ..exact
            },
            DiffLimit::Work,
        ),
        (
            Limits {
                trace_cells: 5,
                ..exact
            },
            DiffLimit::TraceCells,
        ),
        (
            Limits {
                output_rows: 1,
                ..exact
            },
            DiffLimit::OutputRows,
        ),
        (Limits { hunks: 0, ..exact }, DiffLimit::Hunks),
        (
            Limits {
                output_bytes: 7,
                ..exact
            },
            DiffLimit::OutputBytes,
        ),
    ] {
        let mut b = budget(&cancel);
        b.remaining = reduced;
        assert_eq!(
            diff(old, new, &mut b).unwrap_err(),
            DiffError::LimitExceeded(expected)
        );
    }
    let mut expired = budget(&cancel);
    expired.deadline = Instant::now();
    assert_eq!(
        diff(old, new, &mut expired).unwrap_err(),
        DiffError::DeadlineExceeded
    );
    let mut interrupted = budget(&cancel);
    let mut tokens = BTreeMap::new();
    let old = tokenize(old, &mut tokens, &mut interrupted).unwrap();
    let new = tokenize(new, &mut tokens, &mut interrupted).unwrap();
    cancel.store(true, Ordering::Relaxed);
    // Cancel between phases of a per-file operation, with a working budget.
    assert_eq!(
        shortest_edits(&old, &new, &mut interrupted).unwrap_err(),
        DiffError::Cancelled
    );
    assert_eq!(
        diff(b"x", b"y", &mut budget(&cancel)).unwrap_err(),
        DiffError::Cancelled
    );
}

#[test]
fn inconsistent_scripts_fail_before_hunk_assembly() {
    let cancel = AtomicBool::new(false);
    let mut budget = budget(&cancel);
    let mut tokens = BTreeMap::new();
    let old = tokenize(b"a\n", &mut tokens, &mut budget).unwrap();
    let new = tokenize(b"b\n", &mut tokens, &mut budget).unwrap();
    for script in [
        vec![Edit::Equal],
        vec![Edit::Delete],
        vec![Edit::Delete, Edit::Delete, Edit::Add],
        vec![Edit::Delete, Edit::Add, Edit::Equal],
    ] {
        assert_eq!(
            validate_edits(&old, &new, &script, &mut budget),
            Err(DiffError::InconsistentEdit)
        );
    }
    assert!(validate_edits(&old, &new, &[Edit::Delete, Edit::Add], &mut budget).is_ok());
}
