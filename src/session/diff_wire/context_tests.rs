//! US-041: unchanged lines, checked against the content of both sides.
//! SR-10 to SR-14, SR-23, SR-31.
use super::detail_tests::{CMP, Fixture, entry, numbered, page_rows};
use super::*;
use serde_json::{Value, json};

type Reply = Result<Value, ConversionError>;

impl Fixture {
    fn context(&self, file_id: &str, open: bool, range: (usize, usize), edge: Edge) -> Reply {
        let cancelled = AtomicBool::new(false);
        let budget = Budget::new(&cancelled);
        let load = |change: &FileChange<'_>| Ok([change.base().cloned(), change.target().cloned()]);
        let range = ContextRange {
            file_id,
            open,
            start: range.0 as u32,
            count: range.1 as u32,
            edge,
        };
        self.with(|manifest| {
            let reply = |id| context_reply(id, CMP, manifest, range, load, &budget);
            let (long, short) = (reply(MAX_REQUEST_ID)?.bytes, reply(1)?);
            assert!(long.len() <= MAX_RESPONSE && !short.unavailable);
            // The rows do not depend on the request ID.
            assert_eq!(long.len() - short.bytes.len(), 15);
            let reply: Value = serde_json::from_slice(&short.bytes).unwrap();
            let result = &reply["result"];
            assert_eq!(
                (&result["id"], &result["generation"]),
                (&json!(CMP), &json!(1))
            );
            assert_eq!(
                (&result["fileId"], &result["start"]),
                (&json!(file_id), &json!(range.start))
            );
            assert_eq!(result.as_object().unwrap().len(), 5);
            Ok(result["context"].clone())
        })
    }

    fn lines(&self, start: usize, count: usize, edge: Edge) -> Result<Vec<Value>, ConversionError> {
        let context = self.context("f1", self.closed(), (start, count), edge)?;
        assert_eq!(context["kind"], "lines");
        Ok(context["rows"].as_array().unwrap().clone())
    }
}

fn number(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

fn split(bytes: &[u8]) -> Vec<&str> {
    let text = std::str::from_utf8(bytes).unwrap();
    text.split_inclusive('\n').collect()
}

/// Whether a row shows exactly this line, with its ending.
fn shows(row: &Value, line: &str) -> bool {
    let ending = match row["ending"].as_str().unwrap() {
        "lf" => "\n",
        "crlf" => "\r\n",
        _ => "",
    };
    let text = row["text"].as_str().unwrap();
    let body = line
        .strip_suffix('\n')
        .map_or(line, |line| line.strip_suffix('\r').unwrap_or(line));
    line.len() == body.len() + ending.len()
        && line.ends_with(ending)
        && match row["cut"].as_object() {
            None => body == text,
            Some(cut) => {
                let start = number(&cut["before"]);
                body.len() > MAX_FIELD
                    && body.get(start..start + text.len()) == Some(text)
                    && start + text.len() + number(&cut["after"]) == body.len()
            }
        }
}

/// Read every gap of a file, and check that the rows of the detail and of the
/// gaps are together both complete versions. Returns the number of gaps.
fn complete(old: &[u8], new: &[u8], step: usize) -> usize {
    let fixture = Fixture::new(Some(old), Some(new));
    let (old, new) = (split(old), split(new));
    let pages = fixture.pages();
    let rest = number(&pages[0]["rest"]);
    assert!(pages.iter().all(|page| page["rest"] == rest));
    let mut next = (1, 1);
    let mut gaps = 0;
    let mut fill = |next: &mut (usize, usize), hidden: usize| {
        gaps += usize::from(hidden > 0);
        // From both ends in turn, as a viewer can do.
        let (mut first, mut last, mut from_start) = (0, hidden, true);
        let mut rows = vec![None; hidden];
        while first < last {
            let count = step.min(last - first);
            let from = if from_start { first } else { last - count };
            let edge = if from_start { Edge::Start } else { Edge::End };
            let read = fixture.lines(next.1 + from, count, edge).unwrap();
            assert!((1..=count).contains(&read.len()));
            let at = if from_start { from } else { last - read.len() };
            if from_start {
                first += read.len()
            } else {
                last -= read.len()
            }
            for (index, row) in read.into_iter().enumerate() {
                assert!(rows[at + index].replace(row).is_none());
            }
            from_start = !from_start;
        }
        for row in rows.iter().map(|row| row.as_ref().unwrap()) {
            assert_eq!(row["kind"], "context");
            assert_eq!((number(&row["old"]), number(&row["new"])), *next);
            assert!(shows(row, old[next.0 - 1]) && shows(row, new[next.1 - 1]));
            *next = (next.0 + 1, next.1 + 1);
        }
    };
    for row in pages.iter().flat_map(page_rows) {
        let (at, from) = if row["new"].is_null() {
            (&row["old"], next.0)
        } else {
            (&row["new"], next.1)
        };
        fill(&mut next, number(at) - from);
        for (side, lines, next) in [("old", &old, &mut next.0), ("new", &new, &mut next.1)] {
            if !row[side].is_null() {
                assert_eq!(number(&row[side]), *next);
                assert!(shows(row, lines[*next - 1]));
                *next += 1;
            }
        }
    }
    fill(&mut next, rest);
    assert_eq!(next, (old.len() + 1, new.len() + 1));
    gaps
}

// M2: a gap, the changes and the rest are exactly both files.
#[test]
fn a_detail_and_its_gaps_are_both_complete_files() {
    let mut seed = 41_u32;
    let mut random = |limit: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % limit
    };
    let long = ["x".repeat(4096), "é".repeat(2049), "y".repeat(9000)];
    let mut gaps = 0;
    for _ in 0..400 {
        let words = 1 + random(30);
        let line = |random: &mut dyn FnMut(u32) -> u32| {
            let text = match random(60) {
                n @ 0..=2 => long[n as usize].clone(),
                3 => String::new(),
                _ => format!("line {}", random(words)),
            };
            text + if random(5) == 0 { "\r\n" } else { "\n" }
        };
        let mut old: Vec<String> = (0..random(90)).map(|_| line(&mut random)).collect();
        let mut new = Vec::new();
        for text in &old {
            match random(24) {
                0 => (),
                1 => new.push(line(&mut random)),
                2 => new.extend([text.clone(), line(&mut random)]),
                _ => new.push(text.clone()),
            }
        }
        for lines in [&mut old, &mut new] {
            if let Some(last) = lines.last_mut().filter(|_| random(4) == 0) {
                last.truncate(last.trim_end().len());
                if last.is_empty() {
                    lines.pop();
                }
            }
        }
        let (old, new) = (old.concat(), new.concat());
        if old != new {
            gaps += complete(old.as_bytes(), new.as_bytes(), 1 + random(40) as usize);
        }
    }
    assert!(gaps > 400, "{gaps}");
    // An empty side has no gap, and a gap can end without a line ending.
    assert_eq!(complete(b"", b"a\nb\n", 1), 0);
    assert_eq!(complete(b"a\nb", b"", 1), 0);
    let tail = "same\n".repeat(20) + "end";
    let (old, new) = (format!("a\n{tail}"), format!("b\nc\n{tail}"));
    assert_eq!(complete(old.as_bytes(), new.as_bytes(), 500), 1);
}

/// Hunks around the lines 20 and 60 of 100, with one more new line at 20.
fn sample() -> Fixture {
    let old = numbered(100, |n| format!("line {}", n + 1));
    let new = String::from_utf8(old.clone()).unwrap();
    let new = new
        .replace("line 20\n", "new\nnew\n")
        .replace("line 60\n", "new\n");
    Fixture::new(Some(&old), Some(new.as_bytes()))
}

// SR-10 to SR-14: every range that is not completely inside one gap is denied,
// and never answered with a part of it.
#[test]
fn only_a_complete_range_of_one_gap_is_answered() {
    let fixture = sample();
    // On the new side. The old side is one line behind after the first change.
    let gaps = [(1, 16, 0), (25, 57, 1), (65, 101, 1)];
    let mut answered = 0;
    for start in 1..=103 {
        for count in (1..=40).chain([101, 500]) {
            let gap = gaps
                .iter()
                .find(|gap| gap.0 <= start && start + count - 1 <= gap.1);
            for edge in [Edge::Start, Edge::End] {
                let rows = fixture.lines(start, count, edge);
                let Some((_, _, behind)) = gap else {
                    assert_eq!(rows, Err(ConversionError::Selection), "{start} {count}");
                    continue;
                };
                let rows = rows.unwrap();
                assert_eq!(rows.len(), count);
                for (new, row) in (start..).zip(&rows) {
                    assert_eq!(
                        (number(&row["old"]), number(&row["new"])),
                        (new - behind, new)
                    );
                    assert_eq!(row["text"], format!("line {}", new - behind));
                }
                answered += 1;
            }
        }
    }
    assert!(answered > 1000);
    for start in [MAX_LINES, u32::MAX as usize] {
        for count in [1, 500] {
            assert_eq!(
                fixture.lines(start, count, Edge::Start),
                Err(ConversionError::Selection)
            );
        }
    }
}

#[test]
fn only_existing_text_on_both_sides_has_unchanged_lines() {
    use CapturedEntryKind::*;
    let text = numbered(50, |n| format!("line {n}"));
    let changed = [text.as_slice(), b"more\n"].concat();
    let denied = |fixture: &Fixture, file: &str, open| {
        for start in [1, 20, 50] {
            let reply = fixture.context(file, open, (start, 1), Edge::Start);
            assert_eq!(reply, Err(ConversionError::Selection), "line {start}");
        }
    };
    let two = Fixture::new(Some(&text), Some(&changed));
    assert_eq!(two.lines(1, 47, Edge::Start).unwrap().len(), 47);
    for file in ["f2", "f0", "f2000", "f2001", "", "x"] {
        denied(&two, file, false);
    }
    denied(&two, "f1", true);
    denied(&Fixture::new(None, Some(&text)), "f1", false);
    denied(&Fixture::new(Some(&text), None), "f1", false);
    let one = |old, new, bytes: [&[u8]; 2]| {
        let id = if bytes[0] == bytes[1] { 1 } else { 2 };
        Fixture([
            vec![entry(b"file", 1, old, bytes[0])],
            vec![entry(b"file", id, new, bytes[1])],
        ])
    };
    let binary = [changed.as_slice(), b"\0"].concat();
    denied(&one(Regular, Regular, [&text, &binary]), "f1", false);
    denied(&one(Symlink, Symlink, [&text, &changed]), "f1", false);
    denied(&one(Regular, Symlink, [&text, &changed]), "f1", false);
    denied(&one(Regular, Executable, [&text, &text]), "f1", false);
    // A changed mode does not matter.
    let mode = one(Regular, Executable, [&text, &changed]);
    assert_eq!(mode.lines(1, 47, Edge::Start).unwrap().len(), 47);
    // A closed file needs `open`, like its detail.
    let mut lockfile = Fixture([
        vec![entry(b"yarn.lock", 1, Regular, &text)],
        vec![entry(b"yarn.lock", 2, Regular, &changed)],
    ]);
    for (side, bytes) in lockfile.0.iter_mut().zip([&text, &changed]) {
        side[0].set_size(bytes.len() as u64);
    }
    denied(&lockfile, "f1", false);
    assert_eq!(lockfile.lines(1, 47, Edge::End).unwrap().len(), 47);
}

// SR-31: whole rows next to the edge, as many as fit, without a hole.
#[test]
fn a_reply_that_does_not_fit_keeps_the_rows_at_its_edge() {
    let old = numbered(600, |n| {
        format!("{n} {}", "\u{1}".repeat(500 + n % 90 * 40))
    });
    let new = [old.as_slice(), b"more\n"].concat();
    let fixture = Fixture::new(Some(&old), Some(&new));
    let numbers = |rows: &[Value]| {
        rows.iter()
            .map(|row| number(&row["new"]))
            .collect::<Vec<_>>()
    };
    let from_start = numbers(&fixture.lines(51, 500, Edge::Start).unwrap());
    let from_end = numbers(&fixture.lines(51, 500, Edge::End).unwrap());
    let (first, last) = (from_start.len(), from_end.len());
    assert!(first > 1 && last > 1 && first < 100 && last < 100);
    assert_eq!(from_start, (51..51 + first).collect::<Vec<_>>());
    assert_eq!(from_end, (551 - last..551).collect::<Vec<_>>());
    // One more row would not have fitted.
    let size = |start, count| {
        let rows = fixture.lines(start, count, Edge::Start).unwrap();
        (rows.len(), serde_json::to_vec(&rows).unwrap().len())
    };
    for (start, count) in [(51, first), (551 - last, last)] {
        assert_eq!(size(start, count).0, count);
        let next = if start == 51 { 51 + count } else { start - 1 };
        assert!(size(start, count).1 + size(next, 1).1 > MAX_RESPONSE - 200);
    }
}

#[test]
fn an_exhausted_or_cancelled_read_has_no_rows() {
    let fixture = sample();
    let range = ContextRange {
        file_id: "f1",
        open: false,
        start: 1,
        count: 16,
        edge: Edge::Start,
    };
    let read = |cancelled: bool, deadline| {
        let cancelled = AtomicBool::new(cancelled);
        let budget = Budget {
            cancelled: &cancelled,
            deadline,
        };
        let load = |_: &FileChange<'_>| panic!("not closed");
        fixture.with(|manifest| {
            context_reply(1, CMP, manifest, range, load, &budget).map(|reply| {
                (
                    reply.unavailable,
                    serde_json::from_slice::<Value>(&reply.bytes).unwrap(),
                )
            })
        })
    };
    let (unavailable, reply) = read(false, Instant::now()).unwrap();
    assert!(unavailable);
    assert_eq!(
        reply["result"]["context"],
        json!({"kind": "unavailable", "reason": "limit"})
    );
    let later = Instant::now() + DEADLINE;
    assert_eq!(read(true, later), Err(ConversionError::Cancelled));
}
