use super::*;
use crate::diff::{DiffError, lines::diff};
use std::collections::BTreeMap;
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
            "inner functions",
            "function a() {\n".to_owned() + &lines("function b() {} ") + "}",
        ),
        (
            "returned members",
            "function a() {\n return {\n".to_owned() + &lines("b() {}, ") + "};\n}",
        ),
        (
            "nested functions",
            lines(&("function a() {".repeat(32) + &"}".repeat(32) + " ")),
        ),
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

// US-055: a change in a long function belongs to the inner function it is in.

/// So many lines that are no function.
fn filler(count: usize) -> String {
    (0..count)
        .map(|n| format!("  v{n}();\n"))
        .collect::<Vec<_>>()
        .concat()
}

/// `function outer` with these lines, then filler up to `length` lines in all.
fn outer(body: &str, length: usize) -> String {
    let rest = length - 2 - body.lines().count();
    format!("function outer() {{\n{body}{}}}\n", filler(rest))
}

const MOVE: &str = "  const move = () => {\n    step(1);\n  };\n";
const DRAW: &str = "  function draw() {\n    paint();\n  }\n";

/// The labels of two versions of `outer`, which have 50 lines.
#[track_caller]
fn inside(old: &str, new: &str, expected: &[&str]) {
    labels(JavaScript, &outer(old, 50), &outer(new, 50), expected);
}

#[test]
fn a_change_belongs_to_the_innermost_named_function() {
    let old = format!("{MOVE}{DRAW}  start(1);\n");
    let inner = old.replace("step(1)", "step(2)");
    inside(
        &old,
        &inner,
        &["changed outer|move 2..4 2..4 -1 +1", "other -0 +0"],
    );
    let around = old.replace("start(1)", "start(2)");
    inside(
        &old,
        &around,
        &["changed outer 1..50 1..50 -1 +1", "other -0 +0"],
    );
    inside(
        &old,
        &inner.replace("start(1)", "start(2)"),
        &[
            "changed outer 1..50 1..50 -1 +1",
            "changed outer|move 2..4 2..4 -1 +1",
            "other -0 +0",
        ],
    );
}

#[test]
fn an_added_a_removed_and_a_rewritten_inner_function_have_their_labels() {
    let both = format!("{MOVE}{DRAW}");
    // The filler that keeps the length is a change of the outer function.
    let without = format!("{MOVE}  a();\n  b();\n  c();\n");
    inside(
        &without,
        &both,
        &[
            "changed outer 1..50 1..50 -3 +0",
            "added outer|draw - 5..7 -0 +3",
            "other -0 +0",
        ],
    );
    inside(
        &both,
        &without,
        &[
            "changed outer 1..50 1..50 -0 +3",
            "removed outer|draw 5..7 - -3 +0",
            "other -0 +0",
        ],
    );
    // Nothing but the inner function: the outer one is not listed.
    labels(
        JavaScript,
        &outer(MOVE, 50),
        &outer(&both, 53),
        &["added outer|draw - 5..7 -0 +3", "other -0 +0"],
    );
    // Rewritten without a kept line, where it stood.
    let old = format!("{MOVE}  const rewritten = () => go(\n    1);\n");
    let one = "  const turn = () => { left(); }\n";
    let other = "  const turn = () => { right(); }\n";
    labels(
        JavaScript,
        &outer(&format!("{old}{one}"), 50),
        &outer(&format!("{old}{other}"), 50),
        // One line: it has no name.
        &["changed outer 1..50 1..50 -1 +1", "other -0 +0"],
    );
    let lines =
        |word: &str| format!("  function turn() {{ // {word}\n    {word}();\n  }} // {word}\n");
    inside(
        &lines("left"),
        &lines("right"),
        &["changed outer|turn 2..4 2..4 -3 +3", "other -0 +0"],
    );
}

#[test]
fn an_outer_function_that_is_added_or_removed_is_not_divided() {
    let text = outer(MOVE, 50);
    labels(
        JavaScript,
        "",
        &text,
        &["added outer - 1..50 -0 +50", "other -0 +0"],
    );
    labels(
        JavaScript,
        &text,
        "",
        &["removed outer 1..50 - -50 +0", "other -0 +0"],
    );
}

/// The diff can give an added function the comment line above the code after it,
/// and leave one for the outer function. Its own text is still the same.
#[test]
fn a_line_that_the_diff_takes_from_the_outer_function_does_not_list_it() {
    let old = "  //\n  y();\n";
    let new = "  //\n  function f() {\n    z();\n  }\n  //\n  y();\n";
    labels(
        JavaScript,
        &outer(old, 50),
        &outer(new, 54),
        &["added outer|f - 2..5 -0 +3", "other -0 +1"],
    );
}

#[test]
fn inner_functions_are_named_above_40_lines_only() {
    let changed = MOVE.replace("step(1)", "step(2)");
    let inner = "changed outer|move 2..4 2..4 -1 +1";
    for (old, new, expected) in [
        (40, 40, "changed outer 1..40 1..40 -1 +1"),
        (41, 41, inner),
        // The version with more lines counts.
        (40, 41, inner),
        (41, 40, inner),
    ] {
        let (old, new) = (outer(MOVE, old), outer(&changed, new));
        let found = outline_of(JavaScript, &old, &new).expect("outline");
        let names = found.functions.iter().map(|function| &function.name);
        let expected = expected.split(' ').nth(1).expect("name");
        let expected = expected.rsplit('|').next().expect("name");
        assert!(names.clone().any(|name| name == expected), "{old}{new}");
        assert_eq!(names.clone().any(|name| name == "move"), expected == "move");
    }
    // Comments above the outer function count too.
    let above = format!("// about\n{}", outer(MOVE, 40));
    labels(
        JavaScript,
        &above,
        &above.replace("step(1)", "step(2)"),
        &["changed outer|move 3..5 3..5 -1 +1", "other -0 +0"],
    );
}

#[test]
fn an_inner_function_of_more_than_40_lines_is_divided_again() {
    let big = |length: usize, deepest: &str| {
        let third = format!("      function third() {{\n        {deepest}();\n      }}\n");
        let second = format!(
            "    function second() {{\n{third}{}    }}\n",
            filler(length - 5)
        );
        let first = format!("  function first() {{\n{second}{}  }}\n", filler(40));
        format!("function outer() {{\n{first}}}\n")
    };
    let named = |length| {
        let found = outline_of(JavaScript, &big(length, "a"), &big(length, "b")).expect("outline");
        let one = &found.functions[0];
        format!("{}|{}", one.container, one.name)
    };
    assert_eq!(named(41), "outer.first.second|third");
    assert_eq!(named(40), "outer.first|second");
}

#[test]
fn a_name_that_is_not_clear_leaves_its_lines_to_the_function_around_it() {
    let outer_changed = &["changed outer 1..50 1..50 -1 +1", "other -0 +0"];
    // Twice in one container.
    let twice = format!("{MOVE}{MOVE}");
    let changed = format!("{MOVE}{}", MOVE.replace("step(1)", "step(2)"));
    inside(&twice, &changed, outer_changed);
    // And so is what is inside them.
    let one = |value: usize| {
        let snap = format!("    function snap() {{\n      a({value});\n    }}\n");
        let long = format!("  function move() {{\n{snap}{}  }}\n", filler(40));
        format!("function outer() {{\n{long}  function move() {{\n    b();\n  }}\n}}\n")
    };
    labels(
        JavaScript,
        &one(1),
        &one(2),
        &["changed outer 1..50 1..50 -1 +1", "other -0 +0"],
    );
    // It shares a line. The other one stays clear.
    let shared =
        format!("  function one() {{\n    a(1);\n  }} function two() {{\n    b();\n  }}\n{DRAW}");
    inside(&shared, &shared.replace("a(1)", "a(2)"), outer_changed);
    inside(
        &shared,
        &shared.replace("paint", "print"),
        &["changed outer|draw 7..9 7..9 -1 +1", "other -0 +0"],
    );
    // On its first or last line.
    let tight = format!(
        "function outer() {{ function one() {{\n    a(1);\n  }}\n{}}}\n",
        filler(46)
    );
    labels(
        JavaScript,
        &tight,
        &tight.replace("a(1)", "a(2)"),
        outer_changed,
    );
    let tight = format!(
        "function outer() {{\n{}  function one() {{\n    a(1);\n  }} }}\n",
        filler(46)
    );
    labels(
        JavaScript,
        &tight,
        &tight.replace("a(1)", "a(2)"),
        outer_changed,
    );
    // The other version has the name in a form that is no function.
    let call = "  const move = wrap(\n    step,\n  );\n";
    inside(
        call,
        MOVE,
        &["changed outer 1..50 1..50 -3 +3", "other -0 +0"],
    );
    inside(
        MOVE,
        call,
        &["changed outer 1..50 1..50 -3 +3", "other -0 +0"],
    );
}

#[test]
fn the_methods_of_a_returned_object_belong_to_the_function() {
    let body = "  return {\n    move(to) {\n      go(to);\n    },\n    get size() {\n      return 1;\n    },\n  };\n";
    let text = |body: &str| {
        format!(
            "class Board {{\n  create() {{\n{}{body}  }}\n}}\n",
            filler(40)
        )
    };
    labels(
        TypeScript,
        &text(body),
        &text(
            &body
                .replace("go(to)", "walk(to)")
                .replace("return 1", "return 2"),
        ),
        &[
            "changed Board.create|move 44..46 44..46 -1 +1",
            "changed Board.create get|size 47..49 47..49 -1 +1",
            "other -0 +0",
        ],
    );
}

#[test]
fn an_inner_function_that_moved_past_code_leaves_the_outer_one_listed() {
    let code = "  one();\n  two();\n  three();\n  four();\n";
    let old = format!("{code}{MOVE}");
    let new = format!("{MOVE}{code}");
    let found = outline_of(JavaScript, &outer(&old, 50), &outer(&new, 50)).expect("outline");
    assert_eq!(found.functions[0].name, "outer");
    // The inner function changed too, so only the code that moved is outside it.
    let changed = MOVE.replace("step(1)", "step(2)");
    inside(
        &format!("  one();\n{MOVE}"),
        &format!("{changed}  one();\n"),
        &[
            "changed outer 1..50 1..50 -1 +1",
            "changed outer|move 3..5 2..4 -1 +1",
            "other -0 +0",
        ],
    );
}

/// The outer function takes the place of inner ones that exceed a limit, as
/// without them.
#[test]
fn inner_functions_above_a_limit_leave_the_outer_ones() {
    let many = |count: usize, value: usize| {
        let inner = (0..count)
            .map(|n| format!("  function f{n}() {{\n    a({value});\n  }}\n"))
            .collect::<Vec<_>>()
            .concat();
        outer(&inner, 3 * count + 43)
    };
    let names = |old: &str, new: &str| {
        let found = outline_of(JavaScript, old, new).expect("outline");
        let count = found.functions.len();
        (count, found.functions[0].name.clone())
    };
    let outer_only = (1, "outer".to_owned());
    let count = MAX_FUNCTIONS;
    assert_eq!(
        names(&many(count, 1), &many(count, 2)),
        (count, "f0".into())
    );
    let count = MAX_FUNCTIONS + 1;
    assert_eq!(names(&many(count, 1), &many(count, 2)), outer_only);
    let long = |length: usize, value: usize| {
        let name = "a".repeat(length);
        outer(
            &format!("  function {name}() {{\n    a({value});\n  }}\n"),
            50,
        )
    };
    assert_eq!(
        names(&long(MAX_NAME, 1), &long(MAX_NAME, 2)).1.len(),
        MAX_NAME
    );
    assert_eq!(
        names(&long(MAX_NAME + 1, 1), &long(MAX_NAME + 1, 2)),
        outer_only
    );
    // The container of an inner function can be too long as well.
    let deep = |length: usize, value: usize| {
        let name = "b".repeat(length);
        let inner = format!(
            "  function {name}() {{\n    function c() {{\n      a({value});\n    }}\n{}  }}\n",
            filler(40)
        );
        outer(&inner, 100)
    };
    let found = names(&deep(MAX_NAME - 6, 1), &deep(MAX_NAME - 6, 2));
    assert_eq!(found, (1, "c".to_owned()));
    assert_eq!(
        names(&deep(MAX_NAME - 5, 1), &deep(MAX_NAME - 5, 2)),
        outer_only
    );
}

#[test]
fn an_outline_with_inner_functions_keeps_one_without_them() {
    let old = outer(MOVE, 50);
    let new = old.replace("step(1)", "step(2)");
    let found = outline_of(JavaScript, &old, &new).expect("outline");
    let outer = found.outer.expect("fallback");
    assert_eq!(outer.functions.len(), 1);
    assert_eq!(outer.functions[0].name, "outer");
    assert!(outer.outer.is_none());
    let flat = outline_of(
        JavaScript,
        "function a() {\n  b(1);\n}\n",
        "function a() {\n  b(2);\n}\n",
    );
    assert!(flat.expect("outline").outer.is_none());
}

/// A class and a function with one name, which is not valid, would put a method
/// inside the function in one version only. The host refuses that.
#[test]
fn functions_are_never_inside_each_other_in_one_version_only() {
    let class = "class outer {\n  move() {\n    step(1);\n  }\n}\n";
    let old = format!("{class}{}", outer("", 50));
    let new = outer("  function move() {\n    step(2);\n  }\n", 50);
    let found = outline_of(JavaScript, &old, &new).expect("outline");
    assert!(
        found
            .functions
            .iter()
            .all(|function| function.container.is_empty())
    );
}

/// A tree of functions for a generated file. Every name is used once.
struct Node {
    name: usize,
    /// Numbers of the lines of its own, before and after each child.
    own: Vec<Vec<usize>>,
    children: Vec<Node>,
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as usize % limit
    }
}

fn node(random: &mut Random, depth: usize, names: &mut usize, lines: &mut usize) -> Node {
    *names += 1;
    let name = *names;
    let children = if depth < 3 {
        random.below(4 - depth)
    } else {
        0
    };
    let mut own = Vec::new();
    for _ in 0..=children {
        let count = 1 + random.below(30);
        own.push((*lines..*lines + count).collect());
        *lines += count;
    }
    let children = (0..children)
        .map(|_| node(random, depth + 1, names, lines))
        .collect();
    Node {
        name,
        own,
        children,
    }
}

impl Node {
    /// Write it, with `edit` on the text of each of its own lines.
    fn write(&self, out: &mut String, edit: &dyn Fn(usize) -> usize) {
        writeln!(out, "function f{}() {{", self.name).expect("write");
        for (index, own) in self.own.iter().enumerate() {
            for &line in own {
                writeln!(out, "  l{line}({});", edit(line)).expect("write");
            }
            if let Some(child) = self.children.get(index) {
                child.write(out, edit);
            }
        }
        out.push_str("}\n");
    }

    fn length(&self) -> usize {
        let own = self.own.iter().map(Vec::len).sum::<usize>();
        2 + own + self.children.iter().map(Node::length).sum::<usize>()
    }

    /// The changed lines that belong to each named function, by the rule.
    fn model(
        &self,
        changed: &[usize],
        mine: usize,
        named: bool,
        counts: &mut BTreeMap<usize, usize>,
    ) {
        let mine = if named { self.name } else { mine };
        let own = self.own.iter().flatten();
        let own = own.filter(|line| changed.contains(line)).count();
        if own > 0 {
            *counts.entry(mine).or_default() += own;
        }
        let named = named && self.length() > MIN_OUTER;
        for child in &self.children {
            child.model(changed, mine, named, counts);
        }
    }
}

#[test]
fn generated_functions_match_a_simple_model() {
    let mut random = Random(1);
    let (mut inner, mut left_out) = (0, 0);
    for round in 0..1000 {
        let (mut names, mut lines) = (0, 0);
        let tree = node(&mut random, 0, &mut names, &mut lines);
        let changed = (0..1 + random.below(4))
            .map(|_| random.below(lines))
            .collect::<Vec<_>>();
        let (mut old, mut new) = (String::new(), String::new());
        tree.write(&mut old, &|_| 0);
        tree.write(&mut new, &|line| usize::from(changed.contains(&line)));
        let mut expected = BTreeMap::new();
        tree.model(&changed, 0, true, &mut expected);
        let found = outline_of(JavaScript, &old, &new).expect("outline");
        let counts = found
            .functions
            .iter()
            .map(|function| {
                assert_eq!(function.counts.deletions, function.counts.additions);
                let name = function.name[1..].parse::<usize>().expect("number");
                (name, function.counts.additions)
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(counts, expected, "round {round}\n{new}");
        inner += counts.keys().filter(|&&name| name > 1).count();
        left_out += usize::from(!counts.contains_key(&1));
    }
    // The model saw both.
    assert!(inner > 100 && left_out > 100, "{inner} {left_out}");
}
