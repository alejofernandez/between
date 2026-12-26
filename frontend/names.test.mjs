// US-045: international names, written as they are. SR-23, SR-35; T-14.
// Hidden and confusing characters are written as escapes.
import assert from "node:assert/strict";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ stdin: { contents: 'export { displayBytes, displayText, linePieces } from "./src/contract.ts"; export { facts } from "./src/facts.ts"; export * from "./src/file-tree.ts";', resolveDir: "." }, bundle: true, write: false, platform: "node", format: "esm" });
const { displayBytes, displayText, linePieces, facts, namedFiles, matching, buildTree, treeRows } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));

const hex = text => Buffer.from(text).toString("hex");
const shown = text => displayBytes(hex(text));
const bytes = (...values) => displayBytes(Buffer.from(values).toString("hex"));
const written = code => `\\u{${code.toString(16)}}`;
let id = 0;
const file = (oldPath, newPath) => ({ id: `f${++id}`, change: oldPath === null ? "added" : newPath === null ? "deleted" : oldPath === newPath ? "modified" : "renamed", oldPath: oldPath === null ? null : hex(oldPath), newPath: newPath === null ? null : hex(newPath), oldMode: oldPath === null ? null : "100644", newMode: newPath === null ? null : "100644", closed: null });

const international = ["ni\u00f1o.txt", "nin\u0303o.txt", "한글.md", "한글.md".normalize("NFD"), "отчёт.txt", "λόγος.md", "日本語のファイル.txt", "中文/说明.md", "تقرير.txt", "קובץ.txt", "ไฟล์ที่.txt", "हिन्दी.txt", "🎉 party.txt", "Ɓ𝒜𐍈.txt", "\ufffd.txt"];

test("valid UTF-8 is shown as written, and nothing is normalized", () => {
  for (const name of international) assert.equal(shown(name), name, JSON.stringify(name));
  assert.notEqual(shown("ni\u00f1o"), shown("nin\u0303o"));
});

test("two, three and four byte characters at their first and last values", () => {
  for (const code of [0xa1, 0x7ff, 0x800 + 0x100, 0xd7ff, 0xf900, 0xfffd, 0x10000, 0x1f600]) {
    const char = String.fromCodePoint(code);
    assert.equal(shown(`a${char}`), /[\p{Cn}\p{Co}]/u.test(char) ? `a${written(code)}` : `a${char}`, code.toString(16));
  }
  assert.equal(bytes(0xf4, 0x8f, 0xbf, 0xbd), written(0x10fffd));
});

test("overlong forms are bytes, not characters", () => {
  assert.equal(bytes(0xc0, 0xaf), "\\xc0\\xaf");
  assert.equal(bytes(0xc1, 0xbf), "\\xc1\\xbf");
  assert.equal(bytes(0xe0, 0x80, 0xaf), "\\xe0\\x80\\xaf");
  assert.equal(bytes(0xe0, 0x9f, 0xbf), "\\xe0\\x9f\\xbf");
  assert.equal(bytes(0xf0, 0x80, 0x80, 0xaf), "\\xf0\\x80\\x80\\xaf");
  assert.equal(bytes(0xf0, 0x8f, 0xbf, 0xbf), "\\xf0\\x8f\\xbf\\xbf");
});

test("surrogates and values above U+10FFFF are bytes", () => {
  assert.equal(bytes(0xed, 0xa0, 0x80), "\\xed\\xa0\\x80");
  assert.equal(bytes(0xed, 0xbf, 0xbf), "\\xed\\xbf\\xbf");
  assert.equal(bytes(0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80), "\\xed\\xa0\\xbd\\xed\\xb8\\x80");
  assert.equal(bytes(0xf4, 0x90, 0x80, 0x80), "\\xf4\\x90\\x80\\x80");
  assert.equal(bytes(0xf7, 0xbf, 0xbf, 0xbf), "\\xf7\\xbf\\xbf\\xbf");
  assert.equal(bytes(0xf8, 0x88, 0x80, 0x80, 0x80), "\\xf8\\x88\\x80\\x80\\x80");
});

test("cut sequences and invalid bytes leave their valid neighbors", () => {
  assert.equal(bytes(0xed, 0x95), "\\xed\\x95");
  assert.equal(bytes(0xed, 0x95, 0x61), "\\xed\\x95a");
  assert.equal(bytes(0xf0, 0x9f, 0x8e, 0x2f, 0x61), "\\xf0\\x9f\\x8e/a");
  assert.equal(bytes(0xe2, 0xc3, 0xb1), "\\xe2ñ");
  assert.equal(bytes(0xc3, 0xb1, 0x80, 0xc3, 0xb1, 0xff, 0xed, 0x95, 0x9c), "ñ\\x80ñ\\xff한");
  assert.equal(bytes(0xfe, 0xff), "\\xfe\\xff");
});

// Every kind of character that is written out, between two letters.
const hidden = {
  control: [0x00, 0x0a, 0x0d, 0x1b, 0x7f, 0x85, 0x9f],
  format: [0xad, 0x600, 0x200b, 0x200c, 0x200d, 0x200e, 0x202a, 0x202e, 0x2066, 0x2069, 0xfeff, 0xfff9, 0xe0001],
  separator: [0x2028, 0x2029],
  ignorable: [0x34f, 0x115f, 0x1160, 0x17b4, 0x180b, 0x2065, 0x3164, 0xfe00, 0xfe0f, 0xffa0, 0xfff0, 0xe0100],
  space: [0xa0, 0x1680, 0x2000, 0x2003, 0x2009, 0x200a, 0x202f, 0x205f, 0x3000],
  braille: [0x2800],
  private: [0xe000, 0xf8ff, 0xf0000, 0x10fffd],
  unassigned: [0x378, 0x890 + 0x2, 0xfdd0, 0xfffe, 0xffff, 0x3fffd],
};

test("each kind of hidden character is written out, in names and in other single values", () => {
  for (const [kind, codes] of Object.entries(hidden)) for (const code of codes) {
    const text = `a${String.fromCodePoint(code)}b`;
    assert.equal(shown(text), `a${written(code)}b`, `${kind} ${code.toString(16)}`);
    assert.equal(displayText(text), `a${written(code)}b`, `${kind} ${code.toString(16)}`);
  }
  assert.equal(shown("a\tb c\\d"), "a\\tb c\\\\d");
  assert.equal(displayText("a\tb c\\d"), "a\\tb c\\\\d");
});

// Line text does not change in this story.
test("line text writes out the set that it did before", () => {
  const text = "a\u3164b\u00a0c\u2800d\ue000e\u202ef\tg";
  assert.deepEqual(linePieces(text), ["a\u3164b\u00a0c\u2800d\ue000e", "\u202e", "f", "\t", "g"]);
});

test("a combining mark at the start of a part is written out", () => {
  assert.equal(shown("\u0301a"), "\\u{301}a");
  assert.equal(shown("d/\u0301a/b\u0301"), "d/\\u{301}a/b\u0301");
  // Every mark before the first character of the part.
  assert.equal(shown("\u0301\u0302a\u0301"), "\\u{301}\\u{302}a\u0301");
  // Spacing and enclosing marks too.
  assert.equal(shown("\u0903"), "\\u{903}");
  assert.equal(shown("\u20dd"), "\\u{20dd}");
  // Nothing to join: after a byte or a character that is written out.
  assert.equal(bytes(0xff, 0xcc, 0x81), "\\xff\\u{301}");
  assert.equal(shown("a\u200b\u0301"), "a\\u{200b}\\u{301}");
});

test("a mark after four others is written out", () => {
  const marks = count => "\u0301".repeat(count);
  assert.equal(shown(`e${marks(4)}`), `e${marks(4)}`);
  assert.equal(shown(`e${marks(5)}`), `e${marks(4)}\\u{301}`);
  assert.equal(shown(`e${marks(7)}x${marks(4)}`), `e${marks(4)}${"\\u{301}".repeat(3)}x${marks(4)}`);
  // The other single values have no such rule.
  assert.equal(displayText(`\u0301e${marks(6)}`), `\u0301e${marks(6)}`);
});

// A fixed series, so that a failure repeats.
let seed = 45;
const random = limit => (seed = (seed * 48271) % 2147483647) % limit;
const alphabet = ["a", "b", "x", "u", "t", "{", "}", "0", "3", "f", " ", ".", "/", "\\", "\t", "\n", "\u0301", "\u0302", "\u200b", "\u202e", "\ufe0f", "\u00a0", "\u2800", "\u3164", "\ue000", "\u0378", "ñ", "한", "글", "\u1112", "я", "ω", "ت", "א", "ก", "🎉", "\ufffd"];
const word = () => Array.from({ length: random(9) }, () => alphabet[random(alphabet.length)]).join("");
const writtenSet = /(?! )[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Zs}\p{Default_Ignorable_Code_Point}\p{Co}\p{Cn}\u2800\p{Cs}]/u;

test("different paths without invalid bytes are shown differently", () => {
  const seen = new Map();
  for (let at = 0; at < 100000; at++) {
    const path = word();
    const text = shown(path);
    assert.equal(seen.get(text) ?? path, path, JSON.stringify([text, path, seen.get(text)]));
    seen.set(text, path);
  }
  assert.ok(seen.size > 50000, `${seen.size}`);
});

test("no shown name has a character that is written out, for any bytes", () => {
  for (let at = 0; at < 30000; at++) {
    const value = Array.from({ length: 1 + random(12) }, () => random(2) ? random(256) : [0x2f, 0xc2, 0xa0, 0xe2, 0x80, 0xae, 0xcc, 0x81, 0xed, 0xef, 0xbf, 0xf3][random(12)]);
    const text = bytes(...value);
    assert.doesNotMatch(text, writtenSet, JSON.stringify(value));
    assert.doesNotMatch(text, /(^|\/)\p{M}|\p{M}{5}/u, JSON.stringify(value));
  }
  for (let code = 0; code <= 0x10ffff; code += 7) {
    if (code >= 0xd800 && code <= 0xdfff) continue;
    assert.doesNotMatch(shown(String.fromCodePoint(code)), writtenSet, code.toString(16));
  }
});

test("a name is split at its slashes, and the tree has the same text as the path", () => {
  const paths = ["\u0301d/\u0302e/\u0303f", "\u0301d/\u0302e/g", "한글/\u0301x"];
  const list = paths.map(path => file(null, path));
  const rows = treeRows(buildTree(namedFiles(list)), new Set(), null);
  assert.deepEqual(rows.map(row => row.name), ["\\u{301}d/\\u{302}e", "\\u{303}f", "g", "한글", "\\u{301}x"]);
  assert.deepEqual(namedFiles(list).map(entry => entry.path), ["\\u{301}d/\\u{302}e/\\u{303}f", "\\u{301}d/\\u{302}e/g", "한글/\\u{301}x"]);
});

const names = ["ni\u00f1o.txt", "한글.md", "Caf\u00e9/\u00d1and\u00fa.txt", "ΟΔΟΣ.txt"];
for (const form of ["NFC", "NFD"]) test(`the filter finds names that are stored as ${form}, with either form typed`, () => {
  const list = names.map(name => file(null, name.normalize(form)));
  const found = text => matching(namedFiles(list), text).map(entry => entry.path.normalize("NFC"));
  for (const typed of ["NFC", "NFD"]) {
    assert.deepEqual(found("ni\u00f1o".normalize(typed)), [names[0]], typed);
    assert.deepEqual(found("NI\u00d1".normalize(typed)), [names[0]], typed);
    assert.deepEqual(found("한글".normalize(typed)), [names[1]], typed);
    assert.deepEqual(found("글.MD".normalize(typed)), [names[1]], typed);
    assert.deepEqual(found("CAF\u00c9/\u00f1".normalize(typed)), [names[2]], typed);
    // The small sigma has two forms, by its place in a word.
    for (const sigma of ["ΟΔΟΣ", "οδοσ", "οδος", "Σ.txt"]) assert.deepEqual(found(sigma.normalize(typed)), [names[3]], sigma);
  }
  // Accents still count.
  assert.deepEqual(found("nino"), []);
});

test("an unfinished Korean syllable finds the name, and no other letter is taken apart", () => {
  for (const form of ["NFC", "NFD"]) {
    const list = ["\ud55c\uae00.md", "\uac01.md", "ni\u00f1o.txt", "\u00e9.txt"].map(name => file(null, name.normalize(form)));
    const found = text => matching(namedFiles(list), text).map(entry => entry.path.normalize("NFC"));
    for (const typed of ["NFC", "NFD"]) {
      assert.deepEqual(found("\ud558".normalize(typed)), ["\ud55c\uae00.md"], `${form} ${typed}`);
      assert.deepEqual(found("\ud55c\uadf8".normalize(typed)), ["\ud55c\uae00.md"], `${form} ${typed}`);
      assert.deepEqual(found("\uac00".normalize(typed)), ["\uac01.md"], `${form} ${typed}`);
    }
    assert.deepEqual(found("nin"), []);
    assert.deepEqual(found("e.t"), []);
    // A consonant alone is another character than the one in a syllable.
    assert.deepEqual(found("\u314e"), []);
  }
});

const same = "The names look the same, but their characters are different.";
const mixed = "This path mixes Latin letters with Cyrillic or Greek ones, which can look the same.";
const labels = (oldPath, newPath) => facts(file(oldPath, newPath)).map(fact => fact.label);

test("a rename between forms of one name says that the characters differ", () => {
  assert.deepEqual(labels("ni\u00f1o", "nin\u0303o"), ["Renamed from", same]);
  assert.deepEqual(labels("d/한글".normalize("NFD"), "d/한글"), ["Renamed from", same]);
  // The ohm sign is composed to the Greek letter.
  assert.deepEqual(labels("\u2126", "\u03a9"), ["Renamed from", same]);
  assert.deepEqual(labels("nino", "ni\u00f1o"), ["Renamed from"]);
  assert.deepEqual(labels("A", "a"), ["Renamed from"]);
  // Full-width letters are not composed to others.
  assert.deepEqual(labels("a", "\uff41"), ["Renamed from"]);
  for (const [oldPath, newPath] of [["ni\u00f1o", "ni\u00f1o"], [null, "ni\u00f1o"], ["ni\u00f1o", null]]) assert.ok(!labels(oldPath, newPath).includes(same));
  // Two byte paths that only look alike after a byte is written out stay apart.
  assert.ok(!facts({ ...file("a", "b"), oldPath: "ff", newPath: hex("\\xff") }).some(fact => fact.label === same));
});

test("Latin letters with Cyrillic or Greek ones in one run are notable", () => {
  for (const path of ["p\u0430ypal.txt", "d/\u043eK", "x/om\u03bfga.md", "a\u0301\u0431", "p\u0430y/file", "Δx"]) assert.ok(labels(null, path).includes(mixed), JSON.stringify(path));
  for (const path of ["отчёт.txt", "λόγος.md", "readme_отчёт.txt", "отчёт2v", "новый/file", "test한글テスト漢字.md", "привет\u03bb", "a.б", "a-б", "a1б", "a\u200bб", "tab\tя", "\nя", "x/u{я"]) assert.ok(!labels(null, path).includes(mixed), JSON.stringify(path));
  // A written-out byte is not a letter of the name.
  assert.ok(!facts({ ...file(null, "a"), newPath: "ff" + hex("привет") }).some(fact => fact.label === mixed));
  // It also ends a run, as it is written out between the letters.
  assert.ok(!facts({ ...file(null, "a"), newPath: hex("a") + "ff" + hex("б") }).some(fact => fact.label === mixed));
});

test("the mixed path is checked on the old and the new side, and said once", () => {
  assert.deepEqual(labels("p\u0430y", "pay"), ["Renamed from", mixed]);
  assert.deepEqual(labels("pay", "p\u0430y"), ["Renamed from", mixed]);
  assert.deepEqual(labels("p\u0430y", "p\u0430y2"), ["Renamed from", mixed]);
  assert.deepEqual(labels("p\u0430y", null), [mixed]);
  assert.deepEqual(labels("p\u0430y", "p\u0430y"), [mixed]);
});

test("2,000 long Korean names", () => {
  const list = Array.from({ length: 2000 }, (_, n) => file(null, `문서 모음-${n % 20}/${"아주 긴 한글 파일 이름 ".repeat(6)}${n}.md`.normalize(n % 2 ? "NFD" : "NFC")));
  const started = performance.now();
  const named = namedFiles(list);
  const rows = treeRows(buildTree(matching(named, "")), new Set(), null);
  const all = performance.now() - started;
  const again = performance.now();
  const found = matching(named, "파일 이름");
  treeRows(buildTree(found), new Set(), null, true);
  console.log(`  MEASURE 2,000 long Korean names, ${list.reduce((sum, entry) => sum + entry.newPath.length / 2, 0)} bytes of paths: ${rows.length} rows in ${all.toFixed(1)} ms, filtered in ${(performance.now() - again).toFixed(1)} ms`);
  assert.equal(found.length, 2000);
  assert.ok(all < 2000, `${all} ms`);
});
