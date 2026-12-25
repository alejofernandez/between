//! US-036: the shown part of very long lines, checked without the functions
//! that choose it. SR-31, T-11, T-14.
use super::detail_tests::{Fixture, numbered, page_rows};
use super::*;
use serde_json::{Value, json};

const LONG: usize = 4097;

/// The shown rows of a file with these two contents, on all pages.
fn shown(old: Option<&str>, new: Option<&str>) -> Vec<Value> {
    let fixture = Fixture::new(old.map(str::as_bytes), new.map(str::as_bytes));
    let pages = fixture.pages();
    pages.iter().flat_map(page_rows).cloned().collect()
}

fn number(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

/// The start and end of the part, after checking that `cut` describes `line`.
fn part(row: &Value, line: &str) -> (usize, usize) {
    let text = row["text"].as_str().unwrap();
    if line.len() <= 4096 {
        assert_eq!((text, &row["cut"]), (line, &Value::Null));
        return (0, line.len());
    }
    let cut = row["cut"].as_object().expect("a shortened line");
    assert_eq!(cut.len(), 2);
    let start = number(&cut["before"]);
    let end = start + text.len();
    assert_eq!(end + number(&cut["after"]), line.len());
    assert!(!text.is_empty() && text.len() <= 512);
    assert_eq!(line.get(start..end), Some(text));
    // Another character would not fit.
    if let Some(next) = line[end..].chars().next() {
        assert!(text.len() + next.len_utf8() > 512);
    }
    (start, end)
}

#[test]
fn lines_of_4096_bytes_are_complete_and_longer_ones_are_shortened() {
    let normal = |n: usize| format!("entry {n}\n");
    for ending in ["\n", "\r\n", ""] {
        let long = |len| "x".repeat(len) + ending;
        let complete = shown(None, Some(&(normal(1) + &long(4096))));
        assert_eq!(complete[1]["text"].as_str().unwrap().len(), 4096);
        assert_eq!(complete[1]["cut"], Value::Null);
        let rows = shown(None, Some(&(normal(1) + &long(4097))));
        assert_eq!(rows[0], complete[0], "a normal line stays as it is");
        assert_eq!(rows[1]["text"], "x".repeat(512));
        assert_eq!(rows[1]["cut"], json!({"before": 0, "after": 3585}));
        assert_eq!(rows[1]["ending"], complete[1]["ending"]);
    }
    // The length counts bytes, and a character is never divided.
    assert_eq!(shown(None, Some(&"é".repeat(2048)))[0]["cut"], Value::Null);
    let wide = "€".repeat(1366);
    assert_eq!(part(&shown(None, Some(&wide))[0], &wide), (0, 510));
}

#[test]
fn the_first_difference_is_shown_on_both_sides() {
    let x = |n: usize| "x".repeat(n);
    let long = |before: usize, middle: &str, after: usize| x(before) + middle + &x(after);
    // The two lines, and where each part begins. A complete line has no part.
    for (name, old, new, start) in [
        ("at the start", long(0, "a", 5000), long(0, "b", 5000), 0),
        (
            "near the start",
            long(20, "a", 5000),
            long(20, "b", 5000),
            0,
        ),
        ("32 bytes in", long(32, "a", 5000), long(32, "b", 5000), 0),
        ("33 bytes in", long(33, "a", 5000), long(33, "b", 5000), 1),
        (
            "in the middle",
            long(3000, "a", 3000),
            long(3000, "b", 3000),
            2968,
        ),
        ("at the end", long(6000, "a", 0), long(6000, "b", 0), 5968),
        // The characters differ in their last byte, 2 bytes after their start.
        (
            "inside a character",
            long(3000, "€", 3000),
            long(3000, "₭", 3000),
            2970,
        ),
        ("a longer line", x(5000), x(5000) + "new", 4968),
        ("a shorter line", x(5003), x(5000), 4968),
        ("one long line", x(4000), x(5000), 3968),
        ("another long line", x(5000), "short".into(), 0),
    ] {
        let rows = shown(Some(&(old.clone() + "\n")), Some(&(new.clone() + "\n")));
        assert_eq!(rows.len(), 2, "{name}");
        for (row, line) in rows.iter().zip([&old, &new]) {
            let (from, _) = part(row, line);
            assert_eq!(from, if line.len() > 4096 { start } else { 0 }, "{name}");
        }
        assert!(rows[0]["text"] != rows[1]["text"], "{name}");
    }
    // The position is moved back to the start of a character, on both sides.
    let wide = "€".repeat(2000);
    let rows = shown(Some(&(wide.clone() + "a")), Some(&(wide.clone() + "b")));
    assert_eq!(part(&rows[0], &(wide.clone() + "a")).0, 5967);
    assert_eq!(part(&rows[1], &(wide + "b")).0, 5967);
    // Only the ending differs.
    let line = x(LONG);
    let rows = shown(Some(&(line.clone() + "\r\n")), Some(&(line.clone() + "\n")));
    for (row, ending) in rows.iter().zip(["crlf", "lf"]) {
        assert_eq!(part(row, &line).0, 0);
        assert_eq!(row["ending"], ending);
    }
}

#[test]
fn rows_without_a_pair_and_context_rows_start_at_the_beginning() {
    let line = |n: usize, end: &str| format!("{n} {}{end}\n", "x".repeat(5000));
    let old = line(0, "") + &line(1, "old") + &line(2, "") + &line(3, "old");
    let new = line(0, "") + &line(1, "new") + &line(5, "") + &line(2, "") + &line(3, "new");
    let rows = shown(Some(&old), Some(&new));
    let found: Vec<_> = rows
        .iter()
        .map(|row| {
            let before = number(&row["cut"]["before"]);
            (row["kind"].as_str().unwrap(), before)
        })
        .collect();
    let expected = [
        ("context", 0),
        ("deletion", 4970),
        ("addition", 4970),
        ("addition", 0),
        ("context", 0),
        ("deletion", 4970),
        ("addition", 4970),
    ];
    assert_eq!(found, expected);
}

/// A small generator, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }

    fn line(&mut self) -> String {
        let len = [0, 20, 3900, 4090, 4097, 5000, 9000][self.below(7)] + self.below(9);
        let mut line = String::new();
        while line.len() < len {
            line.push(['a', 'é', '€', '😀', '…'][self.below(5)]);
        }
        line
    }

    /// The same line, a part of it, or the line with one other character.
    fn changed(&mut self, line: &str) -> String {
        let at = (0..=self.below(line.len() + 1))
            .rev()
            .find(|&at| line.is_char_boundary(at))
            .unwrap();
        match (self.below(5), line[at..].chars().next()) {
            (0, _) => line.into(),
            (1, _) => line[..at].into(),
            (_, Some(c)) => {
                let other = char::from_u32(c as u32 ^ 1).unwrap();
                format!("{}{other}{}", &line[..at], &line[at + c.len_utf8()..])
            }
            (_, None) => format!("{line}b"),
        }
    }
}

// Generated blocks with different numbers of deleted and added rows, in any
// order. Every row is checked on every page that can hold it.
#[test]
fn generated_blocks_follow_the_rules_on_every_page() {
    let (mut pairs, mut shortened) = (0, 0);
    for seed in 1..=60 {
        let mut random = Random(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(seed));
        // The kind and text of each row, and the text it is compared with.
        let mut rows: Vec<(LineKind, String, Option<String>)> = Vec::new();
        for _ in 0..3 {
            rows.push((LineKind::Context, random.line(), None));
            let old: Vec<_> = (0..random.below(4)).map(|_| random.line()).collect();
            let new: Vec<_> = (0..random.below(4))
                .map(|n| match old.get(n) {
                    Some(line) => random.changed(line),
                    None => random.line(),
                })
                .collect();
            let (mut deleted, mut added) = (0, 0);
            while deleted < old.len() || added < new.len() {
                let delete = added == new.len() || (deleted < old.len() && random.below(2) == 0);
                rows.push(if delete {
                    deleted += 1;
                    let pair = new.get(deleted - 1).cloned();
                    (LineKind::Deletion, old[deleted - 1].clone(), pair)
                } else {
                    added += 1;
                    let pair = old.get(added - 1).cloned();
                    (LineKind::Addition, new[added - 1].clone(), pair)
                });
            }
        }
        let texts: Vec<_> = rows.iter().map(|row| row.1.clone() + "\n").collect();
        let (mut old, mut new) = (0, 0);
        let lines = rows
            .iter()
            .zip(&texts)
            .map(|((kind, ..), text)| {
                let on_old = *kind != LineKind::Addition;
                let on_new = *kind != LineKind::Deletion;
                old += usize::from(on_old);
                new += usize::from(on_new);
                DiffLine {
                    kind: *kind,
                    old_line: on_old.then_some(old),
                    new_line: on_new.then_some(new),
                    bytes: text.as_bytes(),
                }
            })
            .collect();
        let hunks = [Hunk {
            old: LineRange {
                start: 1,
                count: old,
            },
            new: LineRange {
                start: 1,
                count: new,
            },
            lines,
        }];
        let cancelled = AtomicBool::new(false);
        let budget = Budget::new(&cancelled);
        for first in 0..rows.len() {
            for count in 1..=rows.len() - first {
                let page = text_page(&hunks, first, count, MAX_RESPONSE, &budget).unwrap();
                let page = json!({"hunks": page});
                let found = page_rows(&page);
                assert_eq!(found.len(), count);
                for (row, (kind, line, pair)) in found.iter().zip(&rows[first..]) {
                    let (start, end) = part(row, line);
                    if line.len() <= 4096 {
                        continue;
                    }
                    shortened += 1;
                    let Some(pair) = pair.as_ref().filter(|pair| *pair != line) else {
                        assert_eq!(start, 0, "{kind:?}");
                        continue;
                    };
                    pairs += 1;
                    let same = (0..)
                        .find(|&at| line.as_bytes().get(at) != pair.as_bytes().get(at))
                        .unwrap();
                    assert!(start <= same && (same < end || end == line.len()));
                    // The nearest start of a character at or before 32 bytes.
                    let wanted = same.saturating_sub(32);
                    let next = start + line[start..].chars().next().unwrap().len_utf8();
                    assert!(start <= wanted && wanted < next);
                }
            }
        }
    }
    assert!(
        pairs > 1000 && shortened - pairs > 1000,
        "{pairs} {shortened}"
    );
}

// The deleted line is on the first page and the added one on the second.
#[test]
fn a_pair_on_two_pages_keeps_its_position() {
    let side = |word: &str| -> String {
        (0..1500)
            .map(|n| match n {
                1400 => format!("{}{word}\n", "x".repeat(5000)),
                _ => format!("{word} {n}\n"),
            })
            .collect()
    };
    let (old, new) = (side("old"), side("new"));
    let fixture = Fixture::new(Some(old.as_bytes()), Some(new.as_bytes()));
    let pages = fixture.pages();
    assert_eq!(pages.len(), 2);
    let deleted = page_rows(&pages[0])[1400];
    let added = page_rows(&pages[1])[1500 + 1400 - MAX_ROWS];
    for (row, word) in [(deleted, "old"), (added, "new")] {
        assert_eq!(row["cut"], json!({"before": 4968, "after": 0}));
        assert_eq!(row["text"], "x".repeat(32) + word);
    }
}

#[test]
fn many_long_lines_arrive_in_pages() {
    let new = numbered(800, |n| format!("{n} {}", "\u{1}".repeat(5000)));
    let fixture = Fixture::new(None, Some(&new));
    assert!(fixture.closed());
    let pages = fixture.pages();
    assert!(pages.len() > 5);
    let text = String::from_utf8(new).unwrap();
    let rows: Vec<_> = pages.iter().flat_map(page_rows).collect();
    assert_eq!(rows.len(), 800);
    for (row, line) in rows.iter().zip(text.lines()) {
        assert_eq!(part(row, line).0, 0);
    }
}

// The reply has its own time limit, after which it would be unavailable.
#[test]
fn a_line_of_almost_4_mib_is_shown() {
    let len = 4 * 1024 * 1024 - 1;
    let old = "x".repeat(len);
    let new = "x".repeat(len - 1) + "y";
    let rows = shown(Some(&(old.clone() + "\n")), Some(&(new.clone() + "\n")));
    assert_eq!(part(&rows[0], &old), (len - 33, len));
    assert_eq!(part(&rows[1], &new), (len - 33, len));
}
