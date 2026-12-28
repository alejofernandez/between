use super::*;
use std::sync::atomic::AtomicBool;

/// `container name first start end` for each function, or `None` for a doubt.
fn found(language: Language, text: &str) -> Option<Vec<String>> {
    let cancelled = AtomicBool::new(false);
    let mut containers = Containers::default();
    match scan(
        text,
        language,
        &mut containers,
        &mut Budget::new(&cancelled),
    ) {
        Ok(scan) => Some(
            scan.functions
                .iter()
                .map(|function| {
                    let container = containers
                        .text(function.identity.0, usize::MAX)
                        .expect("text");
                    let Function {
                        first, start, end, ..
                    } = function;
                    format!("{container}|{} {first} {start} {end}", function.identity.1)
                })
                .collect(),
        ),
        Err(Stop::Doubt) => None,
        Err(Stop::Budget(error)) => panic!("{error}"),
    }
}

#[track_caller]
fn finds(language: Language, text: &str, expected: &[&str]) {
    let found = found(language, text).unwrap_or_else(|| panic!("doubt in {text}"));
    assert_eq!(found, expected, "{text}");
}

#[track_caller]
fn doubts(languages: &[Language], texts: &[&str]) {
    for &language in languages {
        for text in texts {
            // The function before it is clear, and still nothing is listed.
            let before = if language == Language::Rust {
                "fn first() {}\n"
            } else {
                "function first() {}\n"
            };
            assert_eq!(found(language, before).expect("clear").len(), 1);
            let text = format!("{before}{text}");
            assert_eq!(found(language, &text), None, "{language:?} {text}");
        }
    }
}

use Language::{JavaScript, Rust, Tsx, TypeScript};
const SCRIPTS: [Language; 3] = [TypeScript, Tsx, JavaScript];

#[test]
fn the_extension_gives_the_language() {
    for (path, expected) in [
        ("src/main.rs", Some(Rust)),
        ("a.ts", Some(TypeScript)),
        ("a.mts", Some(TypeScript)),
        ("a.cts", Some(TypeScript)),
        ("a.d.ts", Some(TypeScript)),
        ("a.tsx", Some(Tsx)),
        ("a.js", Some(JavaScript)),
        ("a.mjs", Some(JavaScript)),
        ("a.cjs", Some(JavaScript)),
        ("a.jsx", Some(JavaScript)),
        ("a.RS", None),
        ("a.py", None),
        ("rs", None),
        ("dir.rs/file", None),
        (".rs", None),
        ("dir/.ts", None),
        ("", None),
    ] {
        assert_eq!(Language::of(path.as_bytes()), expected, "{path}");
    }
}

#[test]
fn rust_functions_have_their_containers() {
    finds(
        Rust,
        "use std::fmt;

/// Says hello.
#[must_use]
pub(crate) const unsafe extern \"C\" fn top<'a, T>(value: &'a T) -> [u8; { 1 + 1 }]
where
    T: Fn(u8) -> Vec<Vec<u8>>,
{
    fn inner() {}
    [0; 2]
}
type Pointer = fn(u8) -> u8;
fn first() -> impl Iterator<Item = u8> { x() }
mod outer {
    impl<T: Clone, const N: usize> fmt::Display
        for Wrapper<T, { N }>
    where
        T: fmt::Display,
    {
        async fn show(&self) {}
        const SIZE: usize = 3;
    }
    trait Shape { fn area(&self) -> f64; fn twice(&self) -> f64 { 2.0 * self.area() } }
}
mod other;
fn r#match() {}
",
        &[
            "|top 3 5 11",
            "|first 13 13 13",
            "mod outer > impl<T: Clone, const N: usize> fmt::Display for Wrapper<T, { N }> where T: fmt::Display,|show 20 20 20",
            "mod outer > trait Shape|twice 23 23 23",
            "|match 26 26 26",
        ],
    );
}

#[test]
fn rust_headers_have_the_usual_spaces_in_any_layout() {
    for header in [
        "impl<'a, T: Fn(u8) -> u8 + ?Sized> From<&'a mut [T; 2]> for (Outer<Inner<T>>, *const T)",
        "impl !Send for Shelf",
        "impl<T> Show for T where for<'a> &'a T: Into<Vec<T>>, T: Iterator<Item = u8>",
    ] {
        let tight = found(Rust, &format!("{header} {{ fn a() {{}} }}")).expect("clear");
        assert_eq!(tight, [format!("{header}|a 1 1 1")]);
    }
    let one = found(Rust, "impl From<A> for B { fn a() {} }").expect("clear");
    let other = found(Rust, "impl From < A >\tfor  B { fn a() {} }").expect("clear");
    assert_eq!(one, other);
}

#[test]
fn rust_text_is_no_code() {
    finds(
        Rust,
        r###"// fn a() {
/* fn b() { /* } */ " */
const A: &str = "fn c() { \" \
  }";
const B: &str = r#"fn d() { " \"#;
const C: &[u8] = br"\";
const D: [char; 4] = ['{', '\'', '"', '\u{7d}'];
const E: u8 = b'\'';
fn life<'a>(x: &'a str) -> &'a str { 'outer: loop { break 'outer x; } }
macro_rules! make { ($name:ident) => { fn $name() {} fn made() {} } }
make! { fn g() {} }
fn last() { let r = 1..2; let f = 1.5e-3; }
"###,
        &["|life 9 9 9", "|last 12 12 12"],
    );
}

#[test]
fn rust_inner_documentation_does_not_belong_to_a_function() {
    finds(Rust, "//! About the file.\nfn a() {}\n", &["|a 2 2 2"]);
    finds(Rust, "/*! File */\nfn a() {}\n", &["|a 2 2 2"]);
    finds(Rust, "#![allow(x)]\nfn a() {}\n", &["|a 2 2 2"]);
}

#[test]
fn only_what_is_directly_above_extends_a_function() {
    finds(
        Rust,
        "// far\n\n// near\n#[test]\n\n#[a]\n/// b\nfn a() {}\n",
        &["|a 6 8 8"],
    );
    finds(Rust, "struct A; // of A\nfn a() {}\n", &["|a 2 2 2"]);
    finds(Rust, "struct A; /* of a */ fn a() {}\n", &["|a 1 1 1"]);
    finds(Rust, "/* one\n two */ // three\nfn a() {}\n", &["|a 1 3 3"]);
    finds(
        TypeScript,
        "class A {\n  // note\n  @log('x')\n  @a.b\n  /** doc */\n  run() {}\n  x = 1; // of x\n  stop() {}\n}\n",
        &["A|run 2 6 6", "A|stop 8 8 8"],
    );
}

#[test]
fn script_functions_are_declarations_constants_and_methods() {
    for language in SCRIPTS {
        finds(
            language,
            "#!/usr/bin/env node
import { x } from 'y';
export default async function* top(a, { b } = {}, ...c) {
  function inner() {}
}
const arrow = async (a, b) => {
  return () => {};
};
export const short = a => a + 1;
let expression = function named() {}
var two = () => {}, three = () => {};
const noSemicolon = (a) => a + 1
const object = { method() {}, key: () => {} };
call(function () {});
export class Shape extends Base {
  #secret = 1;
  handler = () => {};
  static count = 0
  constructor(a) { super(a); }
  static async *all() {}
  get size() { return 1; }
  set size(value) {}
  static get size() { return 2; }
  #hidden() {}
  'quoted'() {}
  [computed]() {}
  if() {}
  static { init(); }
  get() {}
}
export default function () {}
function last() {}",
            &[
                "|top 3 3 5",
                "|arrow 6 6 8",
                "|short 9 9 9",
                "|expression 10 10 10",
                "Shape|constructor 19 19 19",
                "Shape static|all 20 20 20",
                "Shape get|size 21 21 21",
                "Shape set|size 22 22 22",
                "Shape static get|size 23 23 23",
                "Shape|#hidden 24 24 24",
                "Shape|if 27 27 27",
                "Shape|get 29 29 29",
                "|last 32 32 32",
            ],
        );
    }
}

// US-055: the functions directly in the body of a function, and the methods of
// an object that it returns.
#[test]
fn functions_directly_in_a_body_are_named_by_it() {
    for language in SCRIPTS {
        finds(
            language,
            "export function create(map) {
  function one(a) {
    return a;
  }
  async function* two() {
  }
  const three = async (a) => {
    a();
  };
  let four = function named() {
  };
  var five = a => {
  };

  // About six.
  /** And more. */
  const six = () => {
  };
  const short = a => a + 1;
  function empty() {}
  const noSemicolon = () => {
  }
}",
            &[
                "|create 1 1 23",
                "create|one 2 2 4",
                "create|two 5 5 6",
                "create|three 7 7 9",
                "create|four 10 10 11",
                "create|five 12 12 13",
                "create|six 15 17 18",
                "create|noSemicolon 21 21 22",
            ],
        );
    }
}

#[test]
fn the_members_of_a_returned_object_are_named() {
    for language in SCRIPTS {
        finds(
            language,
            "const make = () => {
  return {
    move(a) {
    },
    // Why.
    get size() {
      return 1;
    },
    set size(value) {
    },
    async load() {
    },
    *walk() {
    },
    async *both() {
    },
    stop: () => {
    },
    start: async (a) => {
    },
    run: function () {
    },
    go: async function* () {
    },
    lone: async x => {
    },
    short: () => 1,
    inline() {},
    other: memo(() => {
    }),
    async: () => {
    },
    keep: async => {
    },
    shorthand,
    ...rest,
    nested: {
      deep() {
      },
    },
  };
};",
            &[
                "|make 1 1 42",
                "make|move 3 3 4",
                "make get|size 5 6 8",
                "make set|size 9 9 10",
                "make|load 11 11 12",
                "make|walk 13 13 14",
                "make|both 15 15 16",
                "make|stop 17 17 18",
                "make|start 19 19 20",
                "make|run 21 21 22",
                "make|go 23 23 24",
                "make|lone 25 25 26",
                "make|async 31 31 32",
                "make|keep 33 33 34",
            ],
        );
    }
}

#[test]
fn what_is_not_directly_in_a_body_is_not_named() {
    for language in SCRIPTS {
        finds(
            language,
            "function outer() {
  useEffect(() => {
    function inCallback() {
    }
  }, []);
  if (a) {
    function inCondition() {
    }
  }
  for (const b of c) {
    const inLoop = () => {
    };
  }
  describe('x', function () {
    return { inArgument() {
    } };
  });
  const object = {
    notReturned() {
    },
  };
  class Inside {
    method() {
    }
  }
  return
  {
    afterABreak() {
    }
  }
  return wrap({
    wrapped() {
    },
  });
}",
            &["|outer 1 1 35"],
        );
    }
}

#[test]
fn inner_functions_are_named_at_every_level() {
    for language in SCRIPTS {
        finds(
            language,
            "class Store {
  load() {
    function parse() {
      return {
        line() {
          const cut = () => {
          };
        },
      };
    }
  }
}",
            &[
                "Store|load 2 2 11",
                "Store.load|parse 3 3 10",
                "Store.load.parse|line 5 5 8",
                "Store.load.parse.line|cut 6 6 7",
            ],
        );
        // Getters and a function with the name `get` stay apart.
        finds(
            language,
            "function a() {
  function get() {
    function b() {
    }
  }
  return {
    get b() {
    },
  };
}",
            &["|a 1 1 10", "a|get 2 2 5", "a.get|b 3 3 4", "a get|b 7 7 8"],
        );
    }
}

#[test]
fn inner_functions_are_read_up_to_32_containers() {
    let nested = |depth: usize, open: &str, close: &str| {
        format!(
            "function a() {{\n{}k();\n{}}}\n",
            open.repeat(depth),
            close.repeat(depth)
        )
    };
    let deepest = |text: &str| {
        let names = found(TypeScript, text).expect("clear");
        let containers = |name: &String| {
            let container = name.split('|').next().expect("container");
            container.split('.').filter(|part| !part.is_empty()).count()
        };
        (names.len(), names.iter().map(containers).max())
    };
    for (open, close) in [
        ("function b() {\n", "}\n"),
        ("const b = () => {\n", "};\n"),
        ("return {\n c() {\n", "},\n };\n"),
    ] {
        assert_eq!(deepest(&nested(31, open, close)), (32, Some(31)), "{open}");
        assert_eq!(deepest(&nested(32, open, close)), (33, Some(32)), "{open}");
        // Deeper ones are part of the last one, and cost no stack.
        for depth in [33, 40, 2_000] {
            assert_eq!(
                deepest(&nested(depth, open, close)),
                (33, Some(32)),
                "{open}"
            );
        }
    }
    // A class is a container too.
    let method = format!(
        "class A {{\n m() {{\n{}k();\n{} }}\n}}\n",
        "function b() {\n".repeat(100),
        "}\n".repeat(100)
    );
    assert_eq!(found(TypeScript, &method).expect("clear").len(), 32);
}

#[test]
fn typescript_types_are_followed() {
    for language in [TypeScript, Tsx] {
        finds(
            language,
            "export function over(a: string): string;
export function over(a: number): number
export function over(a: any): { a: { b: string } } | Array<Array<{ c: 1 }>> {
  return a;
}
declare function outside(a: string): void;
function guard<T extends { a: string } = { a: 'x' }>(a: unknown): asserts a is T {}
const typed: (a: string) => void = (a) => {};
const generic = <T,>(a: T): Promise<T[]> => { return a };
const many: A, wrong = () => {};
abstract class Box<T extends object> extends Base<T> implements One, Two<T> {
  private readonly items: Array<T> = [];
  constructor(private readonly a: string) { super(); }
  public run(): void;
  public run(a?: string): { ok: boolean } { return x; }
  protected abstract stop(): void;
  override async go<U>(u: U): Promise<Map<U, T>> {}
}
interface Not { method(): void }
type Fn = () => { a: 1 };
namespace Inside { function hidden() {} }
function end(this: Window, a = '}') : void {}
",
            &[
                "|over 3 3 5",
                "|guard 7 7 7",
                "|typed 8 8 8",
                "|generic 9 9 9",
                "Box|constructor 13 13 13",
                "Box|run 15 15 15",
                "Box|go 17 17 17",
                "|end 22 22 22",
            ],
        );
    }
}

/// The function is a value here, and its name is not declared.
#[test]
fn a_function_after_an_operator_is_no_declaration() {
    for language in SCRIPTS {
        finds(
            language,
            "List.prototype.each =\n  function each_item(a) {\n    a();\n  };\nfunction last() {}\n",
            &["|last 5 5 5"],
        );
    }
}

#[test]
fn script_text_is_no_code() {
    for language in SCRIPTS {
        finds(
            language,
            r#"// function a() {
/* function b() { ' */
const c = 'function c() { \' " \
';
const d = `function d() { ${ [`}`, "}", { a: 1 }].map((x) => `${x}`) } } \` ${1}`;
const e = /function e\(\) { [/}'"`] \//g;
const f = a / b / c;
if (x) /'/.test(y);
const g = (1 + 2) / 3; const h = [1] / 2;
function real() { return /}/ }
"#,
            &["|real 10 10 10"],
        );
    }
}

#[test]
fn jsx_text_is_no_code() {
    for language in [Tsx, JavaScript] {
        finds(
            language,
            "const View = () => <div>
  {items}
</div>
const Page = ({ a }) => {
  return (
    <>
      Don't stop // here /* or here
      <Item.Part key={`a`} title=\"it's }\" on={() => { go('}'); }} {...rest} // note
      />
      {a < 3 && a > 1 ? <b>function no() &#123;</b> : null}
      <data-x a:b='\"' />
    </>
  );
};
const Short = () => <p>It's</p>;
function after() {}
",
            &["|Page 4 4 14", "|Short 15 15 15", "|after 16 16 16"],
        );
    }
}

#[test]
fn a_less_than_sign_is_read_by_language() {
    finds(
        TypeScript,
        "const a = <T>(b);\nfunction c() {}\n",
        &["|c 2 2 2"],
    );
    doubts(&[Tsx, JavaScript], &["const a = <T>(b);\n"]);
    for language in SCRIPTS {
        finds(
            language,
            "const a = b < c;\nfunction d() { return b <c || 1 << d || 1 <<e; }\n",
            &["|d 2 2 2"],
        );
    }
}

/// Without a semicolon, the end of an expression is not clear.
#[test]
fn a_function_whose_end_is_not_clear_is_skipped() {
    for (text, expected) in [
        ("const a = () => b\nfunction c() {}\n", &["|c 2 2 2"][..]),
        ("const a = () => b\nc();\n", &[]),
        ("const a = () => b, c = 1;\n", &[]),
        ("const a = () => b\n  .c(1)\n  + 2;\n", &["|a 1 1 3"]),
        ("const a = () => b as\nd;\n", &[]),
        ("const a = () => ({ b: 1 });\n", &["|a 1 1 1"]),
        ("const a = () => {} // end\nconst b = 1;\n", &["|a 1 1 1"]),
        ("const a = () => {}\n(b);\n", &[]),
        ("const a = function () {}.bind(b);\n", &[]),
        ("const a = function () {}, b = 1;\n", &[]),
        ("const a = async () => {};\n", &["|a 1 1 1"]),
        ("const a = async\n() => {};\n", &[]),
        ("const a = memo(() => {});\n", &[]),
        ("const { a } = () => {};\n", &[]),
        ("export default class extends B { c() {} }\n", &[]),
        ("const A = class { b() {} };\n", &[]),
        ("a = () => {};\n", &[]),
        ("{ function a() {} }\n", &[]),
        ("if (x) function a() {}\n", &[]),
    ] {
        for language in SCRIPTS {
            finds(language, text, expected);
        }
    }
}

#[test]
fn what_is_not_clear_gives_nothing_for_the_file() {
    let all = [Rust, TypeScript, Tsx, JavaScript];
    doubts(
        &all,
        &[
            "(", ")", "[}", "{)", "{ (} )", "}", "\"a", "/* a", "\\", "\u{1}", "\u{20ac}",
        ],
    );
    doubts(
        &[Rust],
        &[
            "/* /* */",
            "const A: &str = r#\"a\";",
            "const A: char = '",
            "const A: char = 'ab c'';",
            "fn a()",
            "impl A > B {}",
            "fn a<T(b: C) {}",
            "`",
        ],
    );
    doubts(
        &SCRIPTS,
        &[
            "'a\n'",
            "'a",
            "`a",
            "`${a`",
            "`${a",
            "a = /b",
            "a = /b\n/",
            "a = /[/",
            // After a block it is a regular expression, after an object a division.
            "{} /a/",
            "a++ /b/ c",
            "await /a/",
            "// a\u{2028} b",
            "# a",
        ],
    );
    doubts(&[TypeScript, Tsx], &["a! /b/ c"]);
    doubts(
        &[Tsx, JavaScript],
        &[
            "a = <b>",
            "a = <b></c>",
            "a = <b",
            "a = <b>}</b>",
            "a = <b>></b>",
            "a = <b c=\"></b>",
            "{} <b/>",
            "a = <1",
            "<!-- a",
        ],
    );
}

#[test]
fn at_most_32_containers_are_inside_each_other() {
    let nested = |depth: usize| {
        let open = (0..depth)
            .map(|n| format!("mod m{n} {{ "))
            .collect::<Vec<_>>()
            .concat();
        format!("{open}fn a() {{}}{}", " }".repeat(depth))
    };
    assert_eq!(found(Rust, &nested(32)).expect("clear").len(), 1);
    assert_eq!(found(Rust, &nested(33)), None);
}

const SAMPLES: [(Language, &str); 4] = [
    (
        Rust,
        "/// Doc ~~~
#[a(b = \"~~~\")]
pub fn one<'a>(x: &'a str) -> Vec<Vec<u8>> { let c = '\\''; r#\"~~~\"#; b\"~~~\"; } // ~~~
impl<T> A for B<T> where T: C, { /* ~~~ /* ~~~ */ */ fn two() {} }
",
    ),
    (
        TypeScript,
        "/** ~~~ */
export const one = async <T>(a: T): Promise<T> => { return `~~~${a}~~~`; };
class A { @b('~~~') static get two(): { a: 1 } { return /x[/]y/g; } } // ~~~
",
    ),
    (
        Tsx,
        "// ~~~
const one = ({ a }: P) => <b c=\"~~~\" d={e => '~~~'}>~~~ {a} ~~~<br/></b>;
function two<T,>() { return a < b / 2; }
",
    ),
    (
        JavaScript,
        "const one = () => (<>~~~ {`~~~`} ~~~</>);
class A { #two() { /* ~~~ */ return \"~~~\" } }
",
    ),
];

#[test]
fn text_inside_strings_and_comments_changes_nothing() {
    // None of these ends any of the places above.
    let texts = [
        "",
        "fn x() [",
        "function x() ((",
        "it is",
        "class A [",
        "\u{20ac}\u{1f600}",
        "= ;",
        "a - b",
        "return 1",
        "é",
        "# @ & |",
        "mod impl trait",
    ];
    for (language, sample) in SAMPLES {
        let expected = found(language, sample).expect("clear");
        assert_eq!(expected.len(), 2, "{sample}");
        for text in texts {
            let changed = sample.replace("~~~", text);
            assert_eq!(
                found(language, &changed).as_ref(),
                Some(&expected),
                "{changed}"
            );
        }
    }
}

#[test]
fn a_file_that_is_cut_or_mixed_never_panics() {
    for (_, sample) in SAMPLES {
        for language in [Rust, TypeScript, Tsx, JavaScript] {
            for (at, c) in sample.char_indices() {
                found(language, &sample[..at]);
                found(language, &sample[at..]);
                found(
                    language,
                    &(sample[..at].to_owned() + &sample[at + c.len_utf8()..]),
                );
            }
        }
    }
    // A fixed sequence of pieces that have a meaning.
    let pieces = [
        "fn ",
        "function ",
        "class ",
        "a",
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        "<",
        ">",
        "`",
        "${",
        "'",
        "\"",
        "/",
        "*",
        "\\",
        "\n",
        " ",
        "=",
        "=>",
        "#",
        "r#",
        "@",
        ".",
        ";",
        ":",
        ",",
        "€",
        "é",
        "1",
        "!",
        "impl ",
        "async ",
        "const ",
        "static ",
        "get ",
        "'x",
        "\r",
        "\u{2028}",
        "b'",
    ];
    let mut state = 1u64;
    for _ in 0..20_000 {
        let mut text = String::new();
        for _ in 0..12 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            text.push_str(pieces[(state >> 33) as usize % pieces.len()]);
        }
        for language in [Rust, TypeScript, Tsx, JavaScript] {
            found(language, &text);
        }
    }
}

#[test]
fn the_budget_and_cancellation_stop_the_scanner() {
    let text = "function a() {}\n".repeat(1000);
    let cancelled = AtomicBool::new(true);
    let mut budget = Budget::new(&cancelled);
    let result = scan(&text, JavaScript, &mut Containers::default(), &mut budget);
    assert_eq!(result.err(), Some(Stop::Budget(DiffError::Cancelled)));
    let cancelled = AtomicBool::new(false);
    let mut budget = Budget::new(&cancelled);
    budget.remaining.work = 20_000;
    let result = scan(&text, JavaScript, &mut Containers::default(), &mut budget);
    assert!(matches!(
        result.err(),
        Some(Stop::Budget(DiffError::LimitExceeded(_)))
    ));
}

/// For a comparison with the parser of a compiler. It reads the files named in
/// `BETWEEN_SCAN_FILES`, one path on each line, and prints
/// `path-index name start end` for each function, without the lines above it.
/// The indexes of files with a doubt go to the error output.
///
/// ```text
/// BETWEEN_SCAN_FILES="$(cat list)" cargo test --offline --locked --lib \
///     -- --ignored --nocapture --exact diff::functions::tests::print_functions
/// ```
#[test]
#[ignore = "reads the files named in BETWEEN_SCAN_FILES"]
fn print_functions() {
    let files = std::env::var("BETWEEN_SCAN_FILES").expect("BETWEEN_SCAN_FILES");
    for (index, path) in files.lines().enumerate() {
        let language = Language::of(path.as_bytes()).expect("known extension");
        let text = std::fs::read_to_string(path).expect("readable text");
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled);
        match scan(&text, language, &mut Containers::default(), &mut budget) {
            Ok(scan) => {
                for function in scan.functions {
                    let Function { start, end, .. } = function;
                    println!("{index} {} {start} {end}", function.identity.1);
                }
            }
            Err(stop) => eprintln!("{index} {stop:?}"),
        }
    }
}
