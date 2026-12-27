use super::*;
use crate::diff::{DiffError, lines::diff};
use std::{
    fmt::Write,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn outline_of(language: Language, old: &str, new: &str) -> Option<Outline> {
    let cancelled = AtomicBool::new(false);
    let mut budget = Budget::new(&cancelled);
    let hunks = diff(old.as_bytes(), new.as_bytes(), &mut budget).expect("diff");
    let result = outline([old, new], language, &hunks, &mut budget).unwrap_or_else(|stop| {
        assert_eq!(stop, Stop::Doubt);
        None
    });
    // Every changed line counts exactly once.
    if let Some(outline) = &result {
        let rows = |kind| {
            let lines = hunks.iter().flat_map(|hunk| &hunk.lines);
            lines.filter(|line| line.kind == kind).count()
        };
        let sum = |count: fn(&Counts) -> usize| {
            let counts = outline.functions.iter().map(|function| &function.counts);
            counts.chain([&outline.other]).map(count).sum::<usize>()
        };
        assert_eq!(sum(|counts| counts.deletions), rows(LineKind::Deletion));
        assert_eq!(sum(|counts| counts.additions), rows(LineKind::Addition));
    }
    result
}

/// `change container|name old new -deletions +additions` for each function, and
/// the other changes. Nothing if there is no outline.
#[track_caller]
fn labels(language: Language, old: &str, new: &str, expected: &[&str]) {
    let mut lines = Vec::new();
    if let Some(outline) = outline_of(language, old, new) {
        let span = |span: Option<Span>| {
            span.map_or("-".to_owned(), |Span { start, end }| {
                format!("{start}..{end}")
            })
        };
        for function in &outline.functions {
            let mut line = format!("{:?} ", function.change).to_lowercase();
            if !function.container.is_empty() {
                write!(line, "{}|", function.container).expect("write");
            }
            let Counts {
                deletions,
                additions,
            } = function.counts;
            let (old, new) = (span(function.old), span(function.new));
            write!(
                line,
                "{} {old} {new} -{deletions} +{additions}",
                function.name
            )
            .expect("write");
            lines.push(line);
        }
        let Counts {
            deletions,
            additions,
        } = outline.other;
        lines.push(format!("other -{deletions} +{additions}"));
    }
    assert_eq!(lines, expected, "{old}\n---\n{new}");
}

use Language::{JavaScript, Rust, TypeScript};

#[test]
fn each_label_has_its_condition() {
    labels(
        Rust,
        "use a;
fn keep() {
    same();
}

/// Old notes.
fn gone() {
    old();
}

fn edit(a: u8) {
    kept();
    before();
}
",
        "use b;
fn keep() {
    same();
}

// Not directly above.

/// New notes.
#[inline]
fn fresh() {
    new();
}

fn edit(a: u8) {
    kept();
    after();
    more();
}
",
        &[
            "removed gone 6..9 - -3 +0",
            "added fresh - 8..12 -0 +4",
            "changed edit 11..14 14..18 -1 +2",
            "other -1 +3",
        ],
    );
}

#[test]
fn a_renamed_function_with_kept_lines_has_no_label() {
    labels(
        JavaScript,
        "function a() {\n  kept();\n}\nfunction x() {\n  one();\n  two();\n}\n",
        "function b() {\n  kept();\n}\nfunction x() {\n  one();\n  three();\n}\n",
        &["changed x 4..7 4..7 -1 +1", "other -1 +1"],
    );
}

#[test]
fn a_moved_function_has_no_label() {
    let moved = "function moved() {\n  one();\n  two();\n}\n";
    let rest = "function rest() {\n  1;\n  2;\n  3;\n  4;\n  5;\n}\n";
    labels(
        JavaScript,
        &format!("{moved}{rest}"),
        &format!("{rest}{moved}"),
        &[],
    );
    // The one that stayed is the same, although the diff shows a `}` as added.
    let line = "x();\n";
    labels(
        JavaScript,
        &format!("{line}{moved}{rest}"),
        &format!("{rest}{moved}{line}"),
        &[],
    );
    // Also if another function changes.
    let changed = rest.replace('3', "33");
    labels(
        JavaScript,
        &format!("{moved}{rest}"),
        &format!("{changed}{moved}"),
        &["changed rest 5..11 1..7 -1 +2", "other -4 +3"],
    );
}

#[test]
fn a_name_that_appears_twice_has_no_label() {
    let once = "#[cfg(a)]\nfn a() { 1 }\n";
    let twice = "#[cfg(a)]\nfn a() { 1 }\n#[cfg(b)]\nfn a() { 2 }\n";
    let other = "fn b() {\n    x\n}\n";
    let edited = "fn b() {\n    x;\n    y\n}\n";
    for (old, new) in [(once, twice), (twice, once), ("", twice), (twice, "")] {
        labels(Rust, old, new, &[]);
        assert!(
            outline_of(Rust, &(old.to_owned() + other), &(new.to_owned() + edited)).is_some_and(
                |outline| outline.functions.len() == 1 && outline.functions[0].name == "b"
            )
        );
    }
    // Another container is another function.
    labels(
        Rust,
        "impl A {\n    fn a() {}\n}\n",
        "impl A {\n    fn a() {}\n}\nimpl B {\n    fn a() { 1 }\n}\n",
        &["added impl B|a - 5..5 -0 +1", "other -0 +2"],
    );
}

#[test]
fn a_rewritten_function_is_changed_if_it_did_not_move() {
    // One line.
    labels(
        Rust,
        "fn a() { 1 }\n",
        "fn a() { 2 }\n",
        &["changed a 1..1 1..1 -1 +1", "other -0 +0"],
    );
    // Several lines, and only a bracket is the same.
    labels(
        Rust,
        "fn a() {\n    one();\n}\n",
        "fn a(b: u8) {\n    two();\n}\n",
        &["changed a 1..3 1..3 -2 +2", "other -0 +0"],
    );
    // A new function before it and after it in the same block of lines.
    labels(
        TypeScript,
        "const placed = d => [...place(d)].map(show);\n",
        "const labelled = d => place(d, pairs);\nconst placed = d => [...labelled(d)].map(show);\n",
        &[
            "added labelled - 1..1 -0 +1",
            "changed placed 1..1 2..2 -1 +1",
            "other -0 +0",
        ],
    );
    labels(
        Rust,
        "fn a() { 1 }\n",
        "fn a() { 2 }\nfn b() { 3 }\n",
        &[
            "changed a 1..1 1..1 -1 +1",
            "added b - 2..2 -0 +1",
            "other -0 +0",
        ],
    );
    // Two beside each other. Only brackets and empty lines are unchanged.
    labels(
        Rust,
        "use x;\nfn a() {\n    1\n}\n\nfn b() {\n    2\n}\n",
        "use x;\nfn a(n: u8) {\n    3\n}\n\nfn b(n: u8) {\n    4\n}\n",
        &[
            "changed a 2..4 2..4 -2 +2",
            "changed b 6..8 6..8 -2 +2",
            "other -0 +0",
        ],
    );
}

#[test]
fn a_rewritten_function_that_passed_an_unchanged_line_has_no_label() {
    labels(
        Rust,
        "fn a() { 1 }\nuse x;\n",
        "use x;\nfn a() { 2 }\n",
        &[],
    );
    labels(
        Rust,
        "use x;\nfn a() { 1 }\n",
        "fn a() { 2 }\nuse x;\n",
        &[],
    );
    // With no unchanged line between them, two that swapped places did not move
    // past one.
    labels(
        Rust,
        "fn a() { 1 }\nfn b() { 2 }\n",
        "fn b() { 3 }\nfn a() { 4 }\n",
        &[
            "changed b 2..2 1..1 -1 +1",
            "changed a 1..1 2..2 -1 +1",
            "other -0 +0",
        ],
    );
}

#[test]
fn a_function_with_unchanged_lines_in_one_version_only_is_not_rewritten() {
    // The unchanged line went to another function, and so none is shared.
    let old = "fn a() {\n    keep();\n}\n";
    let new = "fn a() { 1 }\nfn b() {\n    keep();\n}\n";
    labels(Rust, old, new, &[]);
    labels(Rust, new, old, &[]);
}

#[test]
fn a_rewritten_function_keeps_the_other_conditions() {
    // Twice in one version.
    labels(Rust, "fn a() { 1 }\n", "fn a() { 2 }\nfn a() { 3 }\n", &[]);
    labels(Rust, "fn a() { 2 }\nfn a() { 3 }\n", "fn a() { 1 }\n", &[]);
    // In another container it is another function.
    labels(
        Rust,
        "impl A {\n    fn a() { 1 }\n}\n",
        "impl B {\n    fn a() { 2 }\n}\n",
        &[
            "removed impl A|a 2..2 - -1 +0",
            "added impl B|a - 2..2 -0 +1",
            "other -1 +1",
        ],
    );
}

#[test]
fn a_function_without_a_changed_line_has_no_label() {
    labels(
        Rust,
        "use a;\nfn a() { b }\n",
        "use c;\nfn a() { b }\n",
        &[],
    );
    // A comment above it is a changed line of the function.
    labels(
        Rust,
        "// one\nfn a() { b }\n",
        "// two\nfn a() { b }\n",
        &["changed a 1..2 1..2 -1 +1", "other -0 +0"],
    );
}

#[test]
fn kept_comments_do_not_decide() {
    labels(
        Rust,
        "// Same words.\nfn a() { one }\n",
        "// Same words.\nfn b() { two }\n",
        &[
            "removed a 1..2 - -1 +0",
            "added b - 1..2 -0 +1",
            "other -0 +0",
        ],
    );
}

#[test]
fn a_name_that_was_not_clear_before_is_not_new() {
    labels(
        Rust,
        "trait A {\n    fn a();\n}\n",
        "trait A {\n    fn a() {}\n}\n",
        &[],
    );
    for (old, new) in [
        ("const a = () => b\n", "const a = () => {};\n"),
        ("const a = b;\n", "function a() {}\n"),
        ("class A { a = 1; }\n", "class A {\n  a() {}\n}\n"),
        (
            "const A = class { a() {} };\n",
            "class A {\n  a() { b; }\n}\n",
        ),
    ] {
        labels(TypeScript, old, new, &[]);
        labels(TypeScript, new, old, &[]);
    }
}

#[test]
fn functions_that_share_a_line_have_no_label() {
    labels(
        JavaScript,
        "",
        "function a() {} function b() {}\nfunction c() {\n} function d() {}\nfunction e() {}\n",
        &["added e - 4..4 -0 +1", "other -0 +3"],
    );
}

#[test]
fn a_long_diff_counts_lines_outside_of_its_hunks() {
    let body = (0..50)
        .map(|n| format!("  line{n}();\n"))
        .collect::<Vec<_>>()
        .concat();
    let old = format!("function a() {{\n{body}}}\nfunction b() {{\n{body}}}\n");
    // Only the opening line and a line far below it change, in different hunks.
    let new = old
        .replacen("line3()", "line3(1)", 1)
        .replacen("line45()", "line45(1)", 1)
        .replace("function b() {", "function b(c) {");
    labels(
        JavaScript,
        &old,
        &new,
        &[
            "changed a 1..52 1..52 -2 +2",
            "changed b 53..104 53..104 -1 +1",
            "other -0 +0",
        ],
    );
}

#[test]
fn an_outline_above_a_limit_is_not_shortened() {
    let functions = |count: usize| -> String {
        (0..count)
            .map(|n| format!("function f{n}() {{}}\n"))
            .collect::<Vec<_>>()
            .concat()
    };
    let count = |new: &str| outline_of(JavaScript, "", new).map(|outline| outline.functions.len());
    assert_eq!(count(&functions(MAX_FUNCTIONS)), Some(MAX_FUNCTIONS));
    assert_eq!(count(&functions(MAX_FUNCTIONS + 1)), None);
    let name = |length: usize| {
        format!(
            "function {}() {{}}\nfunction b() {{}}\n",
            "a".repeat(length)
        )
    };
    assert_eq!(count(&name(MAX_NAME)), Some(2));
    assert_eq!(count(&name(MAX_NAME + 1)), None);
    let class = |length: usize| {
        let class = "A".repeat(length);
        format!("class {class} {{\n  static b() {{}}\n}}\n")
    };
    assert_eq!(count(&class(MAX_NAME - 7)), Some(1));
    assert_eq!(count(&class(MAX_NAME - 6)), None);
}

/// Inputs of 4 MiB that make the scanner work the most.
/// `cargo test --release --lib -- --ignored --nocapture measure_outline`.
#[test]
#[ignore = "measures time in a release build"]
fn measure_outline() {
    const SIZE: usize = 4 * 1024 * 1024 - 1024;
    // The number of lines is limited, so most of these have long ones.
    let repeat = |piece: &str| piece.repeat(SIZE / piece.len());
    let lines = |piece: &str| {
        let line = piece.repeat(
            32usize
                .div_ceil(piece.len())
                .max(SIZE / 131_000 / piece.len()),
        );
        let line = format!("{line}\n");
        line.repeat(SIZE / line.len())
    };
    let nested = |open: &str, close: &str| open.repeat(4096) + &close.repeat(4096);
    let texts = [
        ("open brackets", repeat("(")),
        ("bracket pairs", lines("()")),
        ("nested brackets", repeat(&nested("(", ")"))),
        ("backticks", lines("`")),
        ("templates", lines("`${a}`;")),
        ("less than", lines("<")),
        ("spaced less than", lines("a < b ")),
        ("elements", lines("(<a><b/></a>);")),
        ("one-line functions", lines("function a() {} ")),
        (
            "one function per line",
            lines("fn a(){}/*......................*/"),
        ),
        ("arrows", lines("let a = b => c, ")),
        ("types", lines("let a: b | ")),
        (
            "decorators",
            "class A {".to_owned() + &lines("@a.a.a.a a() {} ") + "}",
        ),
        ("comments above", lines("/**/ ")),
        ("comments after a chain", {
            let comments = "/**/".repeat(SIZE / 8);
            format!("{}{comments}\nfunction a() {{}}", "a.".repeat(SIZE / 4))
        }),
        ("modifiers", lines("pub const unsafe ")),
        ("exclamation marks", lines("!")),
        ("implementations", lines("impl A < B > { fn c() {} } ")),
        ("quotes", lines("'a' ")),
        ("raw strings", lines("r#\"\"#")),
    ];
    for (name, text) in texts {
        for language in [Rust, TypeScript, Language::Tsx] {
            let old = format!("{text} ");
            let cancelled = AtomicBool::new(false);
            let mut budget = Budget::new(&cancelled);
            budget.deadline += Duration::from_secs(60);
            let started = Instant::now();
            let hunks = match diff(old.as_bytes(), text.as_bytes(), &mut budget) {
                Ok(hunks) => hunks,
                Err(error) => {
                    println!("{name}: no diff, {error}");
                    break;
                }
            };
            let diffed = started.elapsed();
            let work = budget.remaining.work;
            let result = outline([&old, &text], language, &hunks, &mut budget);
            let result = match result {
                Ok(outline) => format!("{:?}", outline.map(|outline| outline.functions.len())),
                Err(stop) => format!("{stop:?}"),
            };
            println!(
                "{name}, {language:?}: diff {diffed:?}, outline {:?}, {} steps, {result}",
                started.elapsed() - diffed,
                work - budget.remaining.work,
            );
        }
    }
}

#[test]
fn cancellation_ends_the_outline() {
    let cancelled = AtomicBool::new(true);
    let mut budget = Budget::new(&cancelled);
    let text = "fn a() {}\n".repeat(1000);
    let result = outline(["", &text], Rust, &[], &mut budget);
    assert_eq!(result.err(), Some(Stop::Budget(DiffError::Cancelled)));
}
