//! US-029: pages of one text diff.
use super::*;
use crate::diff::DiffLine;
use serde_json::{Value, json};

pub(super) const CMP: &str = "fixture";

pub(super) fn entry(path: &[u8], id: u8, kind: CapturedEntryKind, bytes: &[u8]) -> CapturedEntry {
    let id = gix_hash::ObjectId::from_bytes_or_panic(&[id; 20]);
    CapturedEntry::synthetic(path, id, kind, Some(bytes))
}

/// One file, absent on a side without content.
pub(super) struct Fixture(pub(super) [Vec<CapturedEntry>; 2]);

impl Fixture {
    pub(super) fn new(old: Option<&[u8]>, new: Option<&[u8]>) -> Self {
        Self::named(b"file", old, new)
    }

    pub(super) fn named(path: &[u8], old: Option<&[u8]>, new: Option<&[u8]>) -> Self {
        let side = |id, bytes: Option<&[u8]>| {
            bytes
                .map(|bytes| entry(path, id, CapturedEntryKind::Regular, bytes))
                .into_iter()
                .collect()
        };
        Self([side(1, old), side(2, new)])
    }

    pub(super) fn with<T>(&self, check: impl FnOnce(&DiffManifest<'_>) -> T) -> T {
        let cancelled = AtomicBool::new(false);
        check(&DiffManifest::from_entries(1, &self.0[0], &self.0[1], &cancelled).unwrap())
    }

    pub(super) fn closed(&self) -> bool {
        self.with(|manifest| manifest.changes()[0].closed().is_some())
    }

    fn reply(&self, id: u64, open: bool, after: u64) -> Result<Vec<u8>, ConversionError> {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled);
        let load = |change: &FileChange<'_>| Ok([change.base().cloned(), change.target().cloned()]);
        self.with(|manifest| {
            detail_reply(id, CMP, manifest, "f1", open, after, load, &mut budget)
                .map(|reply| reply.bytes)
        })
    }

    /// A page of the content, which a large file needs to be opened for.
    pub(super) fn page(&self, after: usize) -> Result<Value, ConversionError> {
        self.reply(MAX_REQUEST_ID, self.closed(), after as u64)
            .map(|bytes| {
                assert!(bytes.len() <= MAX_RESPONSE);
                let reply: Value = serde_json::from_slice(&bytes).unwrap();
                reply["result"]["detail"].clone()
            })
    }

    /// Follow every page, checking its position and limits.
    pub(super) fn pages(&self) -> Vec<Value> {
        let mut pages: Vec<Value> = Vec::new();
        let mut after = 0;
        loop {
            let page = self.page(after).unwrap();
            assert_eq!(page["kind"], "text");
            assert_eq!(page["after"], after);
            let total = page["total"].as_u64().unwrap() as usize;
            assert!(pages.iter().all(|other| other["total"] == page["total"]));
            let count = page_rows(&page).len();
            assert!(count <= MAX_ROWS && (count > 0 || total == 0));
            assert!(page["hunks"].as_array().unwrap().len() <= MAX_HUNKS);
            pages.push(page);
            after += count;
            if after == total {
                return pages;
            }
        }
    }

    /// The complete diff as the engine computes it, in the form of the wire.
    fn engine(&self) -> Value {
        let cancelled = AtomicBool::new(false);
        self.with(|manifest| {
            let FileDetail::Text(hunks) = manifest.detail(0, &cancelled).unwrap() else {
                panic!("expected text")
            };
            hunks.iter().map(engine_hunk).collect()
        })
    }
}

fn engine_hunk(hunk: &Hunk<'_>) -> Value {
    json!({
        "oldStart": hunk.old.start, "oldCount": hunk.old.count,
        "newStart": hunk.new.start, "newCount": hunk.new.count,
        "rows": hunk.lines.iter().map(engine_row).collect::<Vec<_>>(),
    })
}

fn engine_row(line: &DiffLine<'_>) -> Value {
    let text = std::str::from_utf8(line.bytes).unwrap();
    let (text, ending) = match text.strip_suffix('\n') {
        None => (text, "none"),
        Some(text) => match text.strip_suffix('\r') {
            None => (text, "lf"),
            Some(text) => (text, "crlf"),
        },
    };
    let kind = format!("{:?}", line.kind).to_lowercase();
    json!({"kind": kind, "old": line.old_line, "new": line.new_line, "text": text, "ending": ending, "cut": null})
}

pub(super) fn page_rows(page: &Value) -> Vec<&Value> {
    page["hunks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|hunk| hunk["rows"].as_array().unwrap())
        .collect()
}

/// Join the pieces of each hunk as a viewer does, from only the wire fields.
fn assembled(pages: &[Value]) -> Value {
    let mut hunks: Vec<Value> = Vec::new();
    for page in pages {
        for (index, hunk) in page["hunks"].as_array().unwrap().iter().enumerate() {
            let mut hunk = hunk.clone();
            let continues = hunk.as_object_mut().unwrap().remove("continues").unwrap();
            if continues == false {
                hunks.push(hunk);
                continue;
            }
            assert!(index == 0 && page["after"] != 0);
            let whole = hunks.last_mut().unwrap();
            for (start, count) in [("oldStart", "oldCount"), ("newStart", "newCount")] {
                let (had, more) = (
                    whole[count].as_u64().unwrap(),
                    hunk[count].as_u64().unwrap(),
                );
                if had == 0 {
                    whole[start] = hunk[start].clone();
                }
                whole[count] = json!(had + more);
            }
            let rows = hunk["rows"].as_array().unwrap().clone();
            whole["rows"].as_array_mut().unwrap().extend(rows);
        }
    }
    Value::Array(hunks)
}

/// Apply assembled rows to the old content.
fn applied(old: &[u8], hunks: &Value) -> Vec<u8> {
    let mut old = old.split_inclusive(|&byte| byte == b'\n');
    let (mut result, mut position) = (Vec::new(), 0);
    for row in hunks
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|hunk| hunk["rows"].as_array().unwrap())
    {
        if let Some(line) = row["old"].as_u64() {
            while position + 1 < line {
                result.extend_from_slice(old.next().unwrap());
                position += 1;
            }
            old.next().unwrap();
            position += 1;
        }
        if !row["new"].is_null() {
            result.extend_from_slice(row["text"].as_str().unwrap().as_bytes());
            result.extend_from_slice(match row["ending"].as_str().unwrap() {
                "lf" => b"\n",
                "crlf" => b"\r\n",
                _ => b"",
            });
        }
    }
    old.for_each(|line| result.extend_from_slice(line));
    result
}

pub(super) fn numbered(lines: usize, text: impl Fn(usize) -> String) -> Vec<u8> {
    (0..lines)
        .map(|n| text(n) + "\n")
        .collect::<String>()
        .into_bytes()
}

// M2-06: the pages of a long file join to exactly the engine's diff.
#[test]
fn long_diffs_are_complete_over_their_pages() {
    let plain = |n: usize| format!("entry {n}");
    let old = numbered(3000, plain);
    let scattered = numbered(3000, |n| {
        if n % 9 == 4 {
            format!("new {n}")
        } else {
            plain(n)
        }
    });
    let block = numbered(3000, |n| {
        if (100..2900).contains(&n) {
            format!("new {n}")
        } else {
            plain(n)
        }
    });
    let long = numbered(300, |n| format!("{n} {}", "y".repeat(4000)));
    let escaped = numbered(100, |n| format!("{n} {}", "\u{1}".repeat(4000)));
    for (old, new, least) in [
        (Some(&old), Some(&scattered), 3),
        (Some(&old), Some(&block), 3),
        (None, Some(&old), 2),
        (Some(&old), None, 2),
        (Some(&old), Some(&long), 6),
        (None, Some(&escaped), 9),
    ] {
        let fixture = Fixture::new(old.map(Vec::as_slice), new.map(Vec::as_slice));
        let pages = fixture.pages();
        assert!(pages.len() >= least, "{} pages", pages.len());
        let hunks = assembled(&pages);
        assert!(hunks == fixture.engine());
        let old = old.map(Vec::as_slice).unwrap_or_default();
        assert!(applied(old, &hunks) == new.map(Vec::as_slice).unwrap_or_default());
    }
}

// SR-31: a page is as full as the limits allow, whatever the request ID is.
#[test]
fn pages_are_full_and_independent_of_the_request_id() {
    let new = numbered(400, |n| "é\"".repeat(n * 7 % 1000));
    let fixture = Fixture::new(None, Some(&new));
    let mut after = 0;
    let mut tight = 0;
    loop {
        let bytes = fixture
            .reply(MAX_REQUEST_ID, fixture.closed(), after)
            .unwrap();
        let short = fixture.reply(1, fixture.closed(), after).unwrap();
        assert_eq!(bytes.len() - short.len(), 15);
        let detail = |bytes: &[u8]| {
            serde_json::from_slice::<Value>(bytes).unwrap()["result"]["detail"].clone()
        };
        let page = detail(&bytes);
        assert!(page == detail(&short));
        after += page_rows(&page).len() as u64;
        if after == 400 {
            break;
        }
        let next = &fixture.page(after as usize).unwrap()["hunks"][0]["rows"][0];
        let row = next.to_string().len() + 1;
        assert!(bytes.len() <= MAX_RESPONSE && bytes.len() + row > MAX_RESPONSE);
        tight += 1;
    }
    assert!(tight >= 2);
}

// SR-10–SR-14, SR-31: a position that no page has is denied, never empty.
#[test]
fn positions_outside_the_diff_are_denied() {
    let denied = |fixture: &Fixture, open, after| {
        fixture.reply(1, open, after) == Err(ConversionError::Selection)
    };
    let two = Fixture::new(Some(b"old\n"), Some(b"new\n"));
    assert_eq!(page_rows(&two.page(1).unwrap()).len(), 1);
    for after in [2, 3, 262_143, u64::MAX] {
        assert!(denied(&two, false, after), "after {after}");
    }
    let empty = Fixture::new(None, Some(b""));
    let nothing = json!({"kind":"text","total":0,"after":0,"outline":null,"rest":0,"hunks":[]});
    assert_eq!(empty.page(0).unwrap(), nothing);
    assert!(denied(&empty, false, 1));

    // Every other kind of detail has only one page.
    use CapturedEntryKind::*;
    let one = |path: &[u8], old, new, bytes: [&[u8]; 2]| {
        let id = if bytes[0] == bytes[1] { 1 } else { 2 };
        Fixture([
            vec![entry(path, 1, old, bytes[0])],
            vec![entry(path, id, new, bytes[1])],
        ])
    };
    let mut gitlink = one(b"file", Gitlink, Gitlink, [b"", b"x"]);
    for (side, id) in gitlink.0.iter_mut().zip([1, 2]) {
        let id = gix_hash::ObjectId::from_bytes_or_panic(&[id; 20]);
        side[0] = CapturedEntry::synthetic(b"file", id, Gitlink, None);
    }
    for (kind, fixture) in [
        ("binary", one(b"file", Regular, Regular, [b"\0", b"\0\0"])),
        ("symlink", one(b"file", Symlink, Symlink, [b"a", b"b"])),
        ("gitlink", gitlink),
        ("metadata", one(b"file", Regular, Executable, [b"a", b"a"])),
        ("metadata", one(b"file", Regular, Symlink, [b"a", b"b"])),
    ] {
        assert_eq!(fixture.page(0).unwrap()["kind"], kind);
        assert!(denied(&fixture, false, 1), "{kind}");
    }
}

// The description of a closed file has one page, and its pages need `open`.
#[test]
fn every_page_of_a_closed_file_needs_an_open() {
    let mut lockfile = Fixture([Vec::new(), Vec::new()]);
    for (side, (id, line)) in lockfile.0.iter_mut().zip([(1, "old"), (2, "new")]) {
        let bytes = numbered(1500, |n| format!("{line} {n}"));
        side.push(entry(b"yarn.lock", id, CapturedEntryKind::Regular, &bytes));
        side[0].set_size(bytes.len() as u64);
    }
    let described: Value = serde_json::from_slice(&lockfile.reply(1, false, 0).unwrap()).unwrap();
    assert_eq!(described["result"]["detail"]["kind"], "closed");
    assert_eq!(
        lockfile.reply(1, false, 2048),
        Err(ConversionError::Selection)
    );
    let page: Value = serde_json::from_slice(&lockfile.reply(1, true, 2048).unwrap()).unwrap();
    let detail = &page["result"]["detail"];
    assert_eq!(
        (&detail["after"], &detail["total"]),
        (&json!(2048), &json!(3000))
    );
    assert_eq!(detail["hunks"][0]["continues"], true);
}

// SR-31: too many lines are reported by every page, as in docs/API.md.
#[test]
fn a_diff_above_a_limit_makes_every_page_unavailable() {
    let (_, rest) = include_str!("../../../docs/API.md")
        .split_once("\n```json unavailable\n")
        .unwrap();
    let (example, _) = rest.split_once("\n```").unwrap();
    let example: Value = serde_json::from_str(example).unwrap();
    let fixture = Fixture::new(None, Some(&vec![b'\n'; crate::diff::MAX_LINES + 1]));
    for after in [0, 2048] {
        assert_eq!(fixture.page(after).unwrap(), example);
    }
}

// Pages that end at every position: inside runs of additions, deletions and
// context, between hunks, and at the last row.
#[test]
fn pages_can_end_at_every_position() {
    let old = numbered(60, |n| format!("entry {n}"));
    let new: String = (0..62)
        .filter(|n| !(8..12).contains(n))
        .map(|n| match n {
            20..24 => format!("other {n}\r\nentry {n}\n"),
            40 | 41 => format!("changed {n}\n"),
            61 => "last".into(),
            _ => format!("entry {n}\n"),
        })
        .collect();
    let fixture = Fixture::new(Some(&old), Some(new.as_bytes()));
    let whole = fixture.engine();
    let total = page_rows(&json!({"hunks": whole})).len();
    assert_eq!(whole.as_array().unwrap().len(), 4);
    let cancelled = AtomicBool::new(false);
    let budget = Budget::new(&cancelled);
    fixture.with(|manifest| {
        let FileDetail::Text(hunks) = manifest.detail(0, &cancelled).unwrap() else {
            panic!("expected text")
        };
        let page = |after, rows, room| {
            let hunks = text_page(&hunks, after, rows, room, &budget).unwrap();
            json!({"after": after, "hunks": hunks})
        };
        for first in 0..total {
            for rows in 1..=total - first {
                // Three pages: before `first`, then `rows` rows, then the rest.
                let mut pages = vec![page(first, rows, MAX_RESPONSE)];
                assert_eq!(page_rows(&pages[0]).len(), rows);
                if first > 0 {
                    pages.insert(0, page(0, first, MAX_RESPONSE));
                }
                if first + rows < total {
                    pages.push(page(first + rows, total, MAX_RESPONSE));
                }
                assert!(assembled(&pages) == whole, "{first} {rows}");
            }
            // The measured size is the real one: the page fits in exactly that
            // much room, and in one byte less it loses its last row.
            let full = page(first, 9, MAX_RESPONSE);
            let len = full["hunks"].to_string().len() - 2;
            let count = page_rows(&full).len();
            assert!(page(first, 9, len) == full);
            assert_eq!(page_rows(&page(first, 9, len - 1)).len(), count - 1);
        }
        assert!(text_page(&hunks, 0, 9, 10, &budget).unwrap().is_empty());
    });
}

// US-032: the old side ends without a newline, and every added line now follows
// it, on the same page or on a later one.
#[test]
fn a_deletion_without_a_newline_can_end_a_page() {
    for deleted in [2, MAX_ROWS] {
        let mut old = numbered(deleted, |n| format!("old {n}"));
        old.pop();
        let new = numbered(100, |n| format!("new {n}"));
        let pages = Fixture::new(Some(&old), Some(&new)).pages();
        assert_eq!(pages.len(), 1 + usize::from(deleted == MAX_ROWS));
        let rows: Vec<_> = pages.iter().flat_map(page_rows).collect();
        assert_eq!(rows.len(), deleted + 100);
        for (index, row) in rows.iter().enumerate() {
            let kind = if index < deleted {
                "deletion"
            } else {
                "addition"
            };
            assert_eq!(row["kind"], kind, "row {index}");
            assert_eq!(row["ending"] == "none", index == deleted - 1);
        }
        assert!(applied(&old, &assembled(&pages)) == new);
    }
}

#[test]
fn a_page_holds_128_hunks() {
    let old = numbered(1300, |n| format!("entry {n}"));
    let new = numbered(1300, |n| {
        if n % 10 == 0 {
            "new".into()
        } else {
            format!("entry {n}")
        }
    });
    let pages = Fixture::new(Some(&old), Some(&new)).pages();
    let hunks: Vec<_> = pages
        .iter()
        .map(|page| page["hunks"].as_array().unwrap().len())
        .collect();
    assert_eq!(hunks, [128, 2]);
}

// US-039: the functions are on the first page only, and change no row.
#[test]
fn the_first_page_has_the_outline_and_the_rows_stay_the_same() {
    let version = |word: &str| {
        let lines = (0..1500)
            .map(|n| format!("  {word}({n});\n"))
            .collect::<Vec<_>>()
            .concat();
        format!("use {word};\nfn kept() {{\n  same();\n{lines}}}\nfn {word}<'a>() {{}}\n")
    };
    let (old, new) = (version("one"), version("two"));
    let sides = (Some(old.as_bytes()), Some(new.as_bytes()));
    let pages = Fixture::named(b"a.rs", sides.0, sides.1).pages();
    assert!(pages.len() > 1);
    assert_eq!(
        pages[0]["outline"],
        json!({
            "functions": [
                {"change":"changed","name":"kept","container":"","old":{"start":2,"end":1504},"new":{"start":2,"end":1504},"deletions":1500,"additions":1500},
                {"change":"removed","name":"one","container":"","old":{"start":1505,"end":1505},"new":null,"deletions":1,"additions":0},
                {"change":"added","name":"two","container":"","old":null,"new":{"start":1505,"end":1505},"deletions":0,"additions":1},
            ],
            "other": {"deletions":1,"additions":1},
        })
    );
    for page in &pages[1..] {
        assert_eq!(page["outline"], Value::Null);
    }
    let rows =
        |pages: &[Value]| -> Vec<Value> { pages.iter().flat_map(page_rows).cloned().collect() };
    let plain = Fixture::named(b"a.txt", sides.0, sides.1).pages();
    assert_eq!(plain[0]["outline"], Value::Null);
    assert!(rows(&pages) == rows(&plain));
    // An added or deleted file has one label for all, and two languages none.
    for fixture in [
        Fixture::named(b"a.rs", None, sides.1),
        Fixture::named(b"a.rs", sides.0, None),
    ] {
        assert_eq!(fixture.page(0).unwrap()["outline"], Value::Null);
    }
}

#[test]
fn the_first_page_is_full_with_an_outline() {
    let version = |word: &str| -> String {
        (0..200)
            .map(|n| {
                format!(
                    "fn a{n}() {{\n  k();\n  {word}(\"{}\");\n}}\n",
                    "\\\\".repeat(400)
                )
            })
            .collect::<Vec<_>>()
            .concat()
    };
    let (old, new) = (version("one"), version("two"));
    let fixture = Fixture::named(b"a.rs", Some(old.as_bytes()), Some(new.as_bytes()));
    let bytes = fixture.reply(MAX_REQUEST_ID, false, 0).unwrap();
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    let page = &page["result"]["detail"];
    assert_eq!(page["outline"]["functions"].as_array().unwrap().len(), 200);
    let next = &fixture.page(page_rows(page).len()).unwrap()["hunks"][0]["rows"][0];
    let row = next.to_string().len() + 1;
    assert!(bytes.len() <= MAX_RESPONSE && bytes.len() + row > MAX_RESPONSE);
}

#[test]
fn an_outline_above_64_kib_is_left_out() {
    let outline = |length: usize| {
        let functions = |name: &str| -> String {
            (100..300)
                .map(|n| format!("  fn {name}{n}{}() {{}}\n", "x".repeat(200)))
                .collect::<Vec<_>>()
                .concat()
        };
        let container = "A".repeat(length);
        let new = format!("impl {container} {{\n{}}}\n", functions("f"));
        let old = format!("impl {container} {{\n}}\n");
        let fixture = Fixture::named(b"a.rs", Some(old.as_bytes()), Some(new.as_bytes()));
        fixture.page(0).unwrap()["outline"].clone()
    };
    let base = outline(1).to_string().len();
    assert!(base < 64 * 1024 - 200);
    // Each byte of the container is there 200 times.
    let most = 1 + (64 * 1024 - base) / 200;
    assert!(most < 250);
    assert_eq!(outline(most)["functions"].as_array().unwrap().len(), 200);
    assert_eq!(outline(most + 1), Value::Null);
}

// US-055: inner functions that make the outline too long leave the outer one.
#[test]
fn inner_functions_above_64_kib_leave_the_outer_function() {
    let outline = |count: usize| {
        let version = |value: usize| {
            let outer = "o".repeat(250);
            let inner = (100..100 + count)
                .map(|n| format!("  function f{n}() {{\n    a({value});\n  }}\n"))
                .collect::<Vec<_>>()
                .concat();
            let filler = "  v();\n".repeat(40);
            format!("function {outer}() {{\n{inner}{filler}  w({value});\n}}\n")
        };
        let (old, new) = (version(1), version(2));
        let fixture = Fixture::named(b"a.js", Some(old.as_bytes()), Some(new.as_bytes()));
        fixture.page(0).unwrap()["outline"].clone()
    };
    let functions = |outline: &Value| outline["functions"].as_array().unwrap().len();
    let most = (1..200)
        .take_while(|&count| functions(&outline(count)) == count + 1)
        .last()
        .unwrap();
    assert!(outline(most).to_string().len() <= 64 * 1024);
    let above = outline(most + 1);
    assert_eq!(functions(&above), 1);
    assert_eq!(above["functions"][0]["name"], "o".repeat(250));
}

/// Time of the acceptance cases, one for each process so that its peak memory
/// can be read from outside. `MEASURE_PAGES` is `none` for only the inputs,
/// `first` for one page, or `all` to follow every page and rebuild the file:
/// `MEASURE_CASE=lockfile MEASURE_PAGES=all cargo test --release --lib -- --ignored --nocapture measure_long_details`.
#[test]
#[ignore = "measures time in a release build"]
fn measure_long_details() {
    let setting = |name| std::env::var(name).unwrap_or_default();
    let full = crate::diff::MAX_LINES;
    let sides = |lines, old: &dyn Fn(usize) -> String, new: &dyn Fn(usize) -> String| {
        (Some(numbered(lines, old)), numbered(lines, new))
    };
    let (old, new) = match setting("MEASURE_CASE").as_str() {
        "lockfile" => sides(
            20_000,
            &|n| format!("  \"package-{n}\": \"1.0.0\","),
            &|n| {
                let version = if n % 4 == 1 { "1.0.1" } else { "1.0.0" };
                format!("  \"package-{n}\": \"{version}\",")
            },
        ),
        "rewritten" => sides(10_000, &|n| format!("old line {n}"), &|n| {
            format!("new line {n}")
        }),
        "added" => (None, numbered(100_000, |n| format!("new line {n}"))),
        // 2,048 lines of 2,048 bytes: exactly 4 MiB on each side.
        "bytes" => sides(2048, &|n| format!("a{n:02046}"), &|n| format!("b{n:02046}")),
        "lines" => sides(full, &|n| format!("a{n}"), &|n| format!("b{n}")),
        // Both limits on both sides, and no line in common.
        "limits" => sides(full, &|n| format!("a{n:030}"), &|n| format!("b{n:030}")),
        other => panic!("unknown case {other}"),
    };
    let fixture = Fixture::new(old.as_deref(), Some(&new));
    let start = std::time::Instant::now();
    match setting("MEASURE_PAGES").as_str() {
        "none" => {}
        "first" => {
            let bytes = fixture.reply(1, fixture.closed(), 0).unwrap();
            println!("first page: {:?}, {} bytes", start.elapsed(), bytes.len());
        }
        "all" => {
            let mut slowest = std::time::Duration::ZERO;
            let (mut pages, mut after) = (Vec::new(), 0);
            loop {
                let page_start = std::time::Instant::now();
                let bytes = fixture.reply(1, fixture.closed(), after as u64).unwrap();
                slowest = slowest.max(page_start.elapsed());
                let reply: Value = serde_json::from_slice(&bytes).unwrap();
                let page = reply["result"]["detail"].clone();
                assert_eq!(page["after"], after);
                after += page_rows(&page).len();
                let complete = page["total"] == after;
                pages.push(page);
                if complete {
                    break;
                }
            }
            println!(
                "{after} rows, {} pages: slowest {slowest:?}, all {:?}",
                pages.len(),
                start.elapsed()
            );
            assert!(applied(old.as_deref().unwrap_or_default(), &assembled(&pages)) == new);
        }
        other => panic!("unknown pages {other}"),
    }
}
