use super::*;
use crate::diff::Limits;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

fn budget(cancelled: &AtomicBool) -> Budget<'_> {
    Budget::new(cancelled)
}

// These tests are about results. A busy machine must not end them early.
fn hunks<'a>(old: &'a [u8], new: &'a [u8]) -> Vec<Hunk<'a>> {
    let cancelled = AtomicBool::new(false);
    let mut budget = budget(&cancelled);
    budget.deadline += std::time::Duration::from_secs(60);
    diff(old, new, &mut budget).unwrap()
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
        assert!(
            !hunk.lines.windows(2).any(
                |pair| pair[0].kind == LineKind::Addition && pair[1].kind == LineKind::Deletion
            ),
            "an added line directly before a deleted line"
        );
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
    limits.remaining.trace_cells = 5;
    assert_eq!(
        diff(&old, &new, &mut limits).unwrap_err(),
        DiffError::LimitExceeded(DiffLimit::TraceCells)
    );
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
        input_lines: 1,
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
                input_lines: 0,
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
        line_edits(&old, &new, &mut interrupted).unwrap_err(),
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
            make_hunks(&old, &new, &script, &mut budget).unwrap_err(),
            DiffError::InconsistentEdit
        );
    }
    assert!(make_hunks(&old, &new, &[Edit::Delete, Edit::Add], &mut budget).is_ok());
}

fn numbered(lines: usize, text: impl Fn(usize) -> String) -> Vec<u8> {
    (0..lines)
        .flat_map(|n| (text(n) + "\n").into_bytes())
        .collect()
}

// M2-06, SR-31: a change beyond one search is completed by further searches.
#[test]
fn long_changes_are_complete() {
    let lock = numbered(20_000, |n| format!("entry {n}"));
    let updated = numbered(20_000, |n| {
        let version = if n % 4 == 1 { " updated" } else { "" };
        format!("entry {n}{version}")
    });
    assert_eq!(
        reconstruct(&lock, &updated, &hunks(&lock, &updated)),
        10_000
    );
    let rewritten = numbered(10_000, |n| format!("other {n}"));
    let old = numbered(10_000, |n| format!("entry {n}"));
    assert_eq!(
        reconstruct(&old, &rewritten, &hunks(&old, &rewritten)),
        20_000
    );
}

// A block longer than one search must not lose the unchanged lines after it.
#[test]
fn long_blocks_keep_the_unchanged_lines_after_them() {
    let line = |n: usize| format!("entry {n}\n");
    let lines = |range: std::ops::Range<usize>| range.map(line).collect::<String>();
    let other = |count| String::from_utf8(numbered(count, |n| format!("other {n}"))).unwrap();
    for (removed, added) in [
        (0, 5000),
        (5000, 0),
        (5000, 5000),
        (1000, 7000),
        (7000, 1000),
    ] {
        let old = lines(0..12_000) + "old end\nlast\n";
        let new = lines(0..100) + &other(added) + &lines(100 + removed..12_000) + "new end\nlast\n";
        let result = hunks(old.as_bytes(), new.as_bytes());
        assert_eq!(
            reconstruct(old.as_bytes(), new.as_bytes(), &result),
            removed + added + 2,
            "{removed} removed, {added} added"
        );
        assert_eq!(result.len(), 2);
    }
}

#[test]
fn each_side_has_its_own_line_limit() {
    let full = b"x\n".repeat(131_072);
    let over = b"x\n".repeat(131_073);
    let changed = [&full[2..], b"y\n"].concat();
    assert_eq!(reconstruct(&full, &changed, &hunks(&full, &changed)), 2);
    let cancel = AtomicBool::new(false);
    for (old, new) in [(&over, &full), (&full, &over)] {
        assert_eq!(
            diff(old, new, &mut budget(&cancel)).unwrap_err(),
            DiffError::LimitExceeded(DiffLimit::InputLines)
        );
    }
}

/// A small reproducible generator (xorshift). The tests need no better one.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    /// Up to `lines` lines from an alphabet, the last one possibly unfinished.
    fn text(&mut self, lines: usize, alphabet: usize) -> Vec<u8> {
        let mut text: Vec<u8> = (0..self.below(lines + 1))
            .flat_map(|_| [b'a' + self.below(alphabet) as u8, b'\n'])
            .collect();
        if self.below(4) == 0 {
            text.pop();
        }
        text
    }
}

type Row<'a> = (LineKind, &'a [u8], Option<usize>, Option<usize>);

fn rows<'a>(hunks: &'a [Hunk<'_>]) -> Vec<Row<'a>> {
    hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .map(|row| (row.kind, row.bytes, row.old_line, row.new_line))
        .collect()
}

// M2-06, SR-31: a new search never loses or invents a line, stays within the
// calculated work, and changes nothing below the search distance.
#[test]
fn restarted_searches_rebuild_the_file_and_short_ones_are_optimal() {
    let cancel = AtomicBool::new(false);
    let mut random = Random(0x5eed);
    let (mut restarted, mut longer) = (0, 0);
    for round in 0..20_000 {
        let alphabet = 2 + round % 5;
        let old = random.text(24, alphabet);
        let new = random.text(24, alphabet);
        let shortest = distance(&old, &new);
        let complete = hunks(&old, &new);
        assert_eq!(reconstruct(&old, &new, &complete), shortest);
        for search_distance in [1, 2, 3, 5, 8, 13] {
            let mut limited = budget(&cancel);
            limited.remaining.search_distance = search_distance;
            limited.remaining.trace_cells = (search_distance + 1) * (search_distance + 2) / 2;
            limited.remaining.work = crate::diff::work_limit(24, search_distance);
            let result = diff(&old, &new, &mut limited).unwrap();
            let edits = reconstruct(&old, &new, &result);
            if shortest <= search_distance {
                assert_eq!(rows(&result), rows(&complete));
            } else {
                assert!(edits >= shortest);
                restarted += 1;
                longer += usize::from(edits > shortest);
            }
        }
    }
    // Both kinds of result must be common, or this test shows little.
    assert!(restarted > 40_000 && longer > 1_000, "{restarted} {longer}");
}

/// Each row as its sign and its text without the line ending.
fn signed(hunks: &[Hunk<'_>]) -> Vec<String> {
    rows(hunks)
        .into_iter()
        .map(|(kind, bytes, ..)| {
            let sign = match kind {
                LineKind::Context => ' ',
                LineKind::Deletion => '-',
                LineKind::Addition => '+',
            };
            format!("{sign}{}", String::from_utf8_lossy(bytes).trim_end())
        })
        .collect()
}

// US-032: in each changed block, the deleted lines come first. Unchanged lines
// stay between their blocks, and each side keeps its own order.
#[test]
fn each_block_shows_deletions_before_additions() {
    for (old, new, expected) in [
        ("a\n", "b\n", "-a +b"),
        ("k\na\nb\nz\n", "k\nc\nd\nz\n", " k -a -b +c +d  z"),
        // Additions before an unchanged line stay before the deletions after it.
        ("a\nb\nc\n", "c\nb\na\n", "+c +b  a -b -c"),
        ("a\nk\nb\n", "x\nk\ny\n", "-a +x  k -b +y"),
    ] {
        let result = hunks(old.as_bytes(), new.as_bytes());
        reconstruct(old.as_bytes(), new.as_bytes(), &result);
        assert_eq!(signed(&result).join(" "), expected, "{old:?} {new:?}");
    }
}

// A missing final newline stays with its row, which moves like any other.
#[test]
fn a_missing_final_newline_stays_with_its_line() {
    for (old, new) in [
        ("k\na\nb", "k\nc\nd\n"),
        ("k\na\nb\n", "k\nc\nd"),
        ("k\na\nb", "k\nc\nd"),
    ] {
        let result = hunks(old.as_bytes(), new.as_bytes());
        reconstruct(old.as_bytes(), new.as_bytes(), &result);
        assert_eq!(signed(&result), [" k", "-a", "-b", "+c", "+d"]);
        let rows = rows(&result);
        assert_eq!(rows[2].1.ends_with(b"\n"), old.ends_with('\n'));
        assert_eq!(rows[4].1.ends_with(b"\n"), new.ends_with('\n'));
    }
}

// A search can end and the next one start inside a block, so one search's order
// says nothing about the whole block.
#[test]
fn a_block_with_search_restarts_is_ordered_as_one() {
    let old = numbered(12, |n| format!("old {n}"));
    let new = numbered(12, |n| format!("new {n}"));
    let expected: Vec<_> = (0..12)
        .map(|n| format!("-old {n}"))
        .chain((0..12).map(|n| format!("+new {n}")))
        .collect();
    let cancel = AtomicBool::new(false);
    for search_distance in [1, 2, 3, 5, 8] {
        let mut limited = budget(&cancel);
        limited.remaining.search_distance = search_distance;
        let result = diff(&old, &new, &mut limited).unwrap();
        assert_eq!(reconstruct(&old, &new, &result), 24);
        assert_eq!(signed(&result), expected, "{search_distance}");
    }
}

// The pass on its own, on any script: unchanged lines do not move, each block
// keeps its number of each kind, and both files are rebuilt.
#[test]
fn any_script_is_reordered_within_its_blocks_only() {
    let mut random = Random(0x5eed);
    let cancel = AtomicBool::new(false);
    let mut moved = 0;
    for _ in 0..5_000 {
        let script: Vec<_> = (0..random.below(20))
            .map(|_| [Edit::Equal, Edit::Delete, Edit::Add][random.below(3)])
            .collect();
        // Each line is its own number, so a wrong position cannot match.
        let (mut old, mut new) = (Vec::new(), Vec::new());
        for (n, &edit) in script.iter().enumerate() {
            let line = Line {
                bytes: b"x",
                token: n as u32,
            };
            old.extend((edit != Edit::Add).then_some(line));
            new.extend((edit != Edit::Delete).then_some(line));
        }
        let mut result = script.clone();
        let mut budget = budget(&cancel);
        deletions_first(&mut result, &mut budget).unwrap();
        validate_edits(&old, &new, &result, &mut budget).unwrap();
        let blocks = |edits: &[Edit]| -> Vec<(usize, usize)> {
            edits
                .split(|&edit| edit == Edit::Equal)
                .map(|block| {
                    let deleted = block.iter().filter(|&&edit| edit == Edit::Delete).count();
                    (deleted, block.len() - deleted)
                })
                .collect()
        };
        assert_eq!(blocks(&result), blocks(&script), "{script:?}");
        assert!(
            !result
                .windows(2)
                .any(|pair| pair == [Edit::Add, Edit::Delete]),
            "{script:?}"
        );
        moved += usize::from(result != script);
    }
    assert!(moved > 1_000, "{moved}");
}

// SR-31, SR-32: the pass charges each edit and notices cancellation.
#[test]
fn reordering_is_budgeted_and_cancellable() {
    let cancel = AtomicBool::new(false);
    let mut edits = [Edit::Add, Edit::Delete].repeat(CHECK_STEPS);
    let mut exact = budget(&cancel);
    exact.remaining.work = edits.len();
    deletions_first(&mut edits, &mut exact).unwrap();
    assert_eq!(exact.remaining.work, 0);
    let mut short = budget(&cancel);
    short.remaining.work = edits.len() - 1;
    assert_eq!(
        deletions_first(&mut edits, &mut short),
        Err(DiffError::LimitExceeded(DiffLimit::Work))
    );
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        deletions_first(&mut edits, &mut budget(&cancel)),
        Err(DiffError::Cancelled)
    );
}

#[test]
fn cancellation_and_deadline_are_noticed_within_the_check_interval() {
    let cancel = AtomicBool::new(false);
    for expected in [DiffError::DeadlineExceeded, DiffError::Cancelled] {
        let mut stopped = budget(&cancel);
        for _ in 0..3 * crate::diff::CHECK_STEPS {
            stopped.step().unwrap();
        }
        if expected == DiffError::Cancelled {
            cancel.store(true, Ordering::Relaxed);
        } else {
            stopped.deadline = Instant::now();
        }
        let error = (0..crate::diff::CHECK_STEPS).find_map(|_| stopped.step().err());
        assert_eq!(error, Some(expected));
    }
}

/// Release-only measurement of the engine's worst inputs. Run with
/// `cargo test --release --lib -- --ignored --nocapture measure_worst`.
#[test]
#[ignore = "measures time in a release build"]
fn measure_worst_engine_inputs() {
    let full = crate::diff::MAX_LINES;
    let mut random = Random(0x5eed);
    let mut noise = |alphabet: usize| {
        let values: Vec<_> = (0..full).map(|_| random.below(alphabet)).collect();
        numbered(full, |n| values[n].to_string())
    };
    let cases = [
        (
            "different",
            numbered(full, |n| format!("a{n}")),
            numbered(full, |n| format!("b{n}")),
        ),
        ("noise of 2", noise(2), noise(2)),
        ("noise of 8", noise(8), noise(8)),
        ("noise of 50", noise(50), noise(50)),
        ("noise of 1000", noise(1000), noise(1000)),
        (
            "one repeated",
            numbered(full, |_| "a".into()),
            numbered(full, |n| {
                if n % 2 == 0 {
                    "a".into()
                } else {
                    format!("b{n}")
                }
            }),
        ),
        (
            "thirds",
            numbered(full, |n| {
                if n % 3 == 0 {
                    format!("c{n}")
                } else {
                    "a".into()
                }
            }),
            numbered(full, |n| {
                if n % 3 == 0 {
                    format!("b{n}")
                } else {
                    "a".into()
                }
            }),
        ),
        (
            "runs",
            numbered(full, |n| {
                if n % 100 == 0 {
                    format!("c{n}")
                } else {
                    "a".into()
                }
            }),
            numbered(full, |n| {
                if n % 100 == 0 {
                    format!("b{n}")
                } else {
                    "a".into()
                }
            }),
        ),
        (
            "long runs",
            numbered(full, |n| {
                if n % 1000 < 20 {
                    format!("c{n}")
                } else {
                    "a".into()
                }
            }),
            numbered(full, |n| {
                if n % 1000 < 20 {
                    format!("b{n}")
                } else {
                    "a".into()
                }
            }),
        ),
        (
            "shifted period",
            numbered(full, |n| (n % 7).to_string()),
            numbered(full, |n| ((n * 3) % 11).to_string()),
        ),
    ];
    let cancel = AtomicBool::new(false);
    for (name, old, new) in cases {
        for search_distance in [1000, 2000] {
            let mut measured = budget(&cancel);
            measured.deadline += std::time::Duration::from_secs(60);
            measured.remaining.search_distance = search_distance;
            let before = measured.remaining.work;
            let started = Instant::now();
            let result = diff(&old, &new, &mut measured).unwrap();
            let time = started.elapsed();
            let steps = before - measured.remaining.work;
            let edits = reconstruct(&old, &new, &result);
            println!(
                "{name:15} {search_distance} {time:>10.1?} {:>5} M steps {edits} edits",
                steps / 1_000_000
            );
        }
    }
}
