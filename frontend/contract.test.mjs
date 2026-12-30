// M2-04–M2-06, SR-17, SR-23, SR-31, SR-32; T-05, T-09, T-11, T-14.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { build } from "esbuild";

const built = await build({ entryPoints: ["src/contract.ts"], bundle: true, write: false, platform: "node", format: "esm" });
const { validPage, createListAssembly, createDetailAssembly, joinPage, validSession, validDetail, validRequest, validReply, validChoose, validComments, displayLine, displayText, displayBytes, limits } = await import("data:text/javascript;base64," + Buffer.from(built.outputFiles[0].contents).toString("base64"));
const files = JSON.parse(await readFile(new URL("./test-fixture.json", import.meta.url), "utf8"));
const demo = () => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total: files.length, after: 0, files: files.map(({ detail, ...file }) => structuredClone(file)) });
// One complete single-page list: the page rules plus the assembly rules.
const valid = result => validPage(result, "demo-a", 1, 0) && createListAssembly().add(result);
const detailReply = (file, detail = file.detail) => ({ id: "demo-a", generation: 1, fileId: file.id, detail });
// The first page of a detail: the page rules plus the assembly rules.
const goodDetail = (file, detail = file.detail, open = false) => validDetail(detailReply(file, detail), "demo-a", 1, file, open, 0) &&
  (detail.kind !== "text" || createDetailAssembly().add(detail));
// A complete first page with these hunks.
const text = hunks => ({ kind: "text", total: hunks.reduce((sum, hunk) => sum + hunk.rows.length, 0), after: 0, outline: null, rest: 0, hunks: hunks.map(({ rows, ...ranges }) => ({ ...ranges, continues: false, rows })) });

test("all synthetic detail variants, empty comparison and byte representations", () => {
  assert.ok(valid(demo()));
  for (const file of files) assert.ok(goodDetail(file), file.id);
  assert.ok(valid({ ...demo(), total: 0, files: [] }));
  assert.equal(displayBytes("3c622e5c00ff"), "<b.\\\\\\u{0}\\xff");
  assert.equal(displayText("<em>literal</em>\t\u202e\\"), "<em>literal</em>\\t\\u{202e}\\\\");
  assert.ok(validSession({ comparison: "demo-a", generation: 1, scopes: ["session:read", "diff:read"] }));
  assert.equal(validSession({ comparison: "demo-a", generation: 1, scopes: ["diff:read", "diff:read"] }), false);
});

test("wrong comparison, unsupported shape, generation, duplicate selection and path", () => {
  for (const change of [
    value => { value.id = "demo-b"; },
    value => { value.generation = 0; },
    value => { value.generation = limits.generation + 1; },
    value => { value.extra = true; },
    value => { value.files.push(value.files[0]); value.total++; },
    value => { value.files[1].newPath = value.files[0].newPath; },
    value => { value.files[1].newPath = "invalid hex"; },
    value => { value.files[1].newPath = "6162\n"; },
    value => { value.files[1].id = "f2\n"; },
    value => { value.files[1].detail = { kind: "html" }; },
    value => { value.files[0].change = "added"; },

  ]) {
    const value = demo();
    change(value);
    assert.equal(valid(value), false);
  }
});

test("hunks must have correct ranges, changes, line numbers and final lines", () => {
  for (const change of [
    hunk => { hunk.oldCount++; },
    hunk => { hunk.oldStart = 0; },
    hunk => { hunk.rows[0].new++; },
    hunk => { hunk.rows[0].ending = "none"; },
    hunk => { hunk.rows[2].new = 3; },
    hunk => { hunk.rows[0].text = "embedded\nnewline"; },
    hunk => { hunk.rows[0].text = "\ud800"; },
    hunk => { hunk.rows[0].ending = "unknown"; },
    hunk => { hunk.rows = []; },
    hunk => { hunk.extra = true; },
  ]) {
    const detail = structuredClone(files[0].detail);
    change(detail.hunks[0]);
    assert.equal(goodDetail(files[0], detail), false);
  }
  const gap = structuredClone(files[0].detail);
  gap.hunks[1].newStart++;
  assert.equal(goodDetail(files[0], gap), false);
});

test("file, row, field and serialized response limits reject excess", () => {
  const metadata = count => ({ ...demo(), total: count, files: Array.from({ length: count }, (_, index) => ({ id: `f${index + 1}`, change: "added", oldPath: null, oldMode: null, newPath: Buffer.from(`file-${index}`).toString("hex"), newMode: "100644", closed: null })) });
  assert.ok(valid(metadata(limits.files)));
  assert.equal(valid(metadata(limits.files + 1)), false);
  const manyRows = count => text([{ oldStart: 0, oldCount: 0, newStart: 1, newCount: count, rows: Array.from({ length: count }, (_, index) => ({ kind: "addition", old: null, new: index + 1, text: "x", ending: "lf", cut: null })) }]);
  assert.ok(goodDetail(files[1], manyRows(limits.rows)));
  assert.equal(goodDetail(files[1], manyRows(limits.rows + 1)), false);
  const large = manyRows(1);
  large.hunks[0].rows[0].text = "a".repeat(limits.field);
  assert.ok(goodDetail(files[1], large));
  large.hunks[0].rows[0].text += "a";
  assert.equal(goodDetail(files[1], large), false);
  const escaped = manyRows(128);
  for (const row of escaped.hunks[0].rows) row.text = "\u0001".repeat(1024);
  assert.equal(goodDetail(files[1], escaped), false, "JSON escaping exceeds serialized size despite bounded raw text");
});


test("aggregate hunk count is bounded and duplicate or sparse arrays fail", () => {
  const manyHunks = count => text(Array.from({ length: count }, (_, index) => {
    const line = index * 3 + 1;
    return { oldStart: line, oldCount: 1, newStart: line, newCount: 1, rows: [
      { kind: "deletion", old: line, new: null, text: "old", ending: "lf", cut: null },
      { kind: "addition", old: null, new: line, text: "new", ending: "lf", cut: null },
    ] };
  }));
  assert.ok(goodDetail(files[0], manyHunks(limits.hunks)));
  assert.equal(goodDetail(files[0], manyHunks(limits.hunks + 1)), false);
  const sparse = demo();
  delete sparse.files[0];
  assert.equal(valid(sparse), false);
  const extra = demo();
  extra.files.unknown = true;
  assert.equal(valid(extra), false);
});


test("manifest/detail correlation, missing fields, scope-independent request shape, and empty addition", () => {
  const file = files[1];
  assert.ok(goodDetail(file, text([])));
  assert.equal(goodDetail(files[0], text([])), false);
  assert.equal(validDetail({...detailReply(file), fileId: "f1"}, "demo-a", 1, file, false, 0), false);
  assert.equal(validDetail({...detailReply(file), generation: 2}, "demo-a", 1, file, false, 0), false);
  assert.equal(goodDetail(files[6], { kind: "symlink", old: "zz", new: "aa" }), false);
  assert.equal(goodDetail(files[7], { kind: "gitlink", old: "deadbeef", new: "aa" }), false);
  assert.ok(validRequest({v:11, id:1, op:"session:read", resource:null}));
  assert.equal(validRequest({v:11,id:1,op:"session:read"}), false);
  assert.equal(validRequest({v:9,id:1,op:"session:read",resource:null}), false);
  const manifest = {v:11,id:2,op:"diff:manifest",resource:"demo-a",generation:1,after:0};
  assert.ok(validRequest(manifest));
  assert.ok(validRequest({...manifest, after: 1999}));
  for (const after of [-1, 1.5, 2000, "0", undefined]) assert.equal(validRequest({...manifest, after}), false, `after ${after}`);
  for (const fileId of ["f65", "f2000"]) assert.ok(validRequest({v:11,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId,open:false,after:0}));
  assert.equal(validRequest({v:11,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f2001",open:false,after:0}), false);
  assert.ok(validRequest({v:11,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f1",open:false,after:0}));
  assert.equal(validRequest({v:11,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:"f01",open:false,after:0}), false);
});


const content = (size, byte = "ab") => ({ size, oid: byte.repeat(20) });
const mib = 1024 * 1024;
const closedFile = (closed, fields = {}) => ({ ...files[0], closed, ...fields });
const closedDetail = (reason, old, next, openable = true) => ({ kind: "closed", reason, old, new: next, openable });

test("a closed reason belongs only to a file whose detail needs content", () => {
  const list = file => validPage({ ...demo(), total: 1, files: [file] }, "demo-a", 1, 0);
  const file = ({ detail, ...rest }, closed) => ({ ...rest, id: "f1", closed });
  const { detail, ...plain } = files[0];
  for (const closed of ["lockfile", "large", "deferred", null]) assert.ok(list(file(plain, closed)), `${closed}`);
  for (const closed of ["other", "", true, undefined]) assert.equal(list(file(plain, closed)), false, `${closed}`);
  const { closed: _, ...missing } = file(plain, null);
  assert.equal(list(missing), false);
  for (const entry of files.filter(entry => ["renamed", "mode-changed", "type-changed"].includes(entry.change) || entry.newMode === "160000")) {
    assert.ok(list(file(entry, null)), entry.change);
    assert.equal(list(file(entry, "large")), false, entry.change);
  }
  const link = files.find(entry => entry.newMode === "120000" && entry.oldMode === "120000");
  assert.ok(list(file(link, "deferred")));
  assert.equal(list(file(link, "lockfile")), false);
});

test("a closed file is described until it is opened, and no other file is", () => {
  const small = content(10), exact = content(mib / 2), large = content(mib / 2 + 1), top = content(4 * mib), above = content(4 * mib + 1);
  const accepts = (reason, old, next, openable = true) => goodDetail(closedFile(reason), closedDetail(reason, old, next, openable));
  assert.ok(accepts("lockfile", small, small));
  assert.ok(accepts("lockfile", small, top));
  assert.ok(accepts("lockfile", small, above, false));
  assert.ok(accepts("large", large, small));
  assert.ok(accepts("large", small, content(Number.MAX_SAFE_INTEGER), false));
  assert.ok(accepts("deferred", exact, content(0)));
  assert.equal(accepts("large", exact, exact), false, "large at the limit");
  assert.equal(accepts("deferred", large, small), false, "deferred above the large limit");
  assert.equal(accepts("large", small, above, true), false, "openable above the limit");
  assert.equal(accepts("large", small, top, false), false, "not openable at the limit");
  assert.equal(accepts("lockfile", null, small), false, "missing side");
  for (const bad of [{ size: 1 }, { ...small, extra: 1 }, content(-1), content(1.5), content(Number.MAX_SAFE_INTEGER + 1), content(1, "AB"), content(1, "a")]) {
    assert.equal(accepts("lockfile", small, bad), false, JSON.stringify(bad));
  }
  const file = closedFile("lockfile"), detail = closedDetail("lockfile", small, small);
  const { detail: loaded } = files[0];
  assert.equal(goodDetail(file, detail, true), false, "closed reply to an open");
  assert.equal(goodDetail(closedFile("large"), closedDetail("deferred", small, small)), false, "other reason");
  assert.equal(goodDetail(closedFile(null), detail), false, "closed reply for another file");
  assert.equal(goodDetail(file, loaded), false, "content without an open");
  assert.ok(goodDetail(file, loaded, true));
  assert.equal(goodDetail(closedFile(null), loaded, true), false, "open for another file");
  assert.equal(goodDetail(file, { kind: "metadata" }, true), false, "an opened file is never only metadata");
  const added = { ...files[1], closed: "large" };
  assert.ok(goodDetail(added, closedDetail("large", null, large)));
  assert.equal(goodDetail(added, closedDetail("large", large, large)), false, "absent side");
});

test("binary sides and unavailable reasons are exact", () => {
  const file = files.find(entry => entry.detail.kind === "binary");
  assert.ok(goodDetail(file, { kind: "binary", old: content(0), new: content(4 * mib) }));
  assert.equal(goodDetail(file, { kind: "binary", old: content(0), new: content(4 * mib + 1) }), false);
  assert.equal(goodDetail(file, { kind: "binary" }), false);
  assert.equal(goodDetail(file, { kind: "binary", old: null, new: content(1) }), false);
  const closed = closedFile("large");
  for (const reason of ["limit", "changed", "unreadable"]) {
    assert.ok(goodDetail(closed, { kind: "unavailable", reason }, true), reason);
    assert.equal(goodDetail(closed, { kind: "unavailable", reason }), reason === "limit", `${reason} without an open`);
  }
  assert.equal(goodDetail(closed, { kind: "unavailable", reason: "other" }, true), false);
  assert.equal(goodDetail(closed, { kind: "unavailable" }, true), false);
});

test("a detail request always says whether to open", () => {
  const request = { v: 11, id: 2, op: "diff:detail", resource: "demo-a", generation: 1, fileId: "f1", after: 0 };
  for (const open of [true, false]) assert.ok(validRequest({ ...request, open }));
  for (const open of [undefined, null, 1, "true"]) assert.equal(validRequest({ ...request, open }), false);
  assert.equal(validRequest(request), false);
});

test("a detail request always has a row position", () => {
  const { after: _, ...request } = { v: 11, id: 2, op: "diff:detail", resource: "demo-a", generation: 1, fileId: "f1", open: false, after: 0 };
  for (const after of [0, 1, limits.detailRows - 1]) assert.ok(validRequest({ ...request, after }), `after ${after}`);
  for (const after of [-1, 1.5, limits.detailRows, "0", null, undefined]) assert.equal(validRequest({ ...request, after }), false, `after ${after}`);
  assert.equal(validRequest(request), false);
});

test("full validated RPC envelope at exact 256 KiB boundary", () => {
  const file = files[1];
  const request = {v:11,id:2,op:"diff:detail",resource:"demo-a",generation:1,fileId:file.id,open:false,after:0};
  const rows = Array.from({length:64}, (_,index) => ({kind:"addition",old:null,new:index+1,text:"a".repeat(3900),ending:"lf", cut: null}));
  const reply = {v:11,id:2,result:detailReply(file,text([{oldStart:0,oldCount:0,newStart:1,newCount:64,rows}]))};
  let remaining = limits.responseBytes - Buffer.byteLength(JSON.stringify(reply));
  for (const row of rows) {
    const append = Math.min(remaining, 4095 - row.text.length);
    row.text += "a".repeat(append); remaining -= append;
    if (!remaining) break;
  }
  assert.equal(remaining,0);
  assert.equal(Buffer.byteLength(JSON.stringify(reply)),limits.responseBytes);
  assert.ok(validReply(reply,request,file));
  rows[0].text += "a";
  assert.equal(validReply(reply,request,file),false);
});

const hex = text => Buffer.from(text).toString("hex");
const added = (number, path = `file-${String(number).padStart(5, "0")}`) =>
  ({ id: `f${number}`, change: "added", oldPath: null, oldMode: null, newPath: hex(path), newMode: "100644", closed: null });
const page = (after, count, total, extra = {}) => ({ id: "demo-a", text: "Synthetic comparison A", generation: 1, listed: true, total, after,
  files: Array.from({ length: count }, (_, index) => added(after + index + 1)), ...extra });
const unlisted = (total, extra = {}) => page(0, 0, total, { listed: false, ...extra });
function assemble(...pages) {
  const list = createListAssembly();
  return pages.map(value => validPage(value, "demo-a", 1, value.after) && list.add(value));
}

test("a single page is exact, bounded and echoes its position", () => {
  assert.ok(validPage(page(0, 2, 5), "demo-a", 1, 0));
  assert.ok(validPage(page(2, 3, 5), "demo-a", 1, 2));
  assert.ok(validPage(page(0, 0, 0), "demo-a", 1, 0));
  assert.ok(validPage(unlisted(2001), "demo-a", 1, 0));
  assert.ok(validPage(unlisted(65536), "demo-a", 1, 0));
  for (const [name, value, after = value.after] of [
    ["empty non-final page", page(0, 0, 5), 0],
    ["empty later page", page(2, 0, 5), 2],
    ["other position", page(2, 1, 5), 1],
    ["more files than the total", page(0, 3, 2)],
    ["IDs that do not follow the position", page(2, 1, 5, { files: [added(1)] })],
    ["listed above the file limit", page(0, 1, 2001)],
    ["total above the reader limit", unlisted(65537)],
    ["unlisted with files", unlisted(2001, { files: [added(1)] })],
    ["unlisted at a later position", unlisted(2001, { after: 1 })],
    ["unlisted and empty", unlisted(0)],
    ["listed is not a boolean", page(0, 1, 1, { listed: 1 })],
    ["fractional total", page(0, 1, 1.5)],
  ]) assert.equal(validPage(value, "demo-a", 1, after), false, name);
  // The IDs follow the requested position, but the echoed position does not.
  assert.equal(validPage(page(2, 1, 5, { files: [added(2)] }), "demo-a", 1, 1), false, "position echo");
  const missing = page(0, 1, 1);
  delete missing.total;
  assert.equal(validPage(missing, "demo-a", 1, 0), false);
});

test("pages assemble in order and only a complete list is exposed", () => {
  const list = createListAssembly();
  assert.equal(list.next(), undefined);
  assert.ok(list.add(page(0, 1000, 2000)));
  assert.equal(list.next(), 1000);
  assert.equal(list.comparison(), undefined);
  assert.deepEqual(list.progress(), { received: 1000, total: 2000 });
  assert.ok(list.add(page(1000, 1000, 2000)));
  assert.equal(list.next(), undefined);
  assert.equal(list.comparison().files.length, 2000);
  assert.equal(list.comparison().files[1999].id, "f2000");
  assert.equal(list.add(page(1000, 1000, 2000)), false);
  const empty = createListAssembly();
  assert.ok(empty.add(page(0, 0, 0)));
  assert.deepEqual(empty.comparison().files, []);
  const large = createListAssembly();
  assert.ok(large.add(unlisted(2001)));
  assert.equal(large.comparison().listed, false);
  assert.equal(large.comparison().total, 2001);
  assert.equal(large.next(), undefined);
});

test("inconsistent page sequences are rejected", () => {
  const first = () => page(0, 2, 4);
  const second = extra => page(2, 2, 4, extra);
  assert.deepEqual(assemble(first(), second()), [true, true]);
  for (const [name, value] of [
    ["gap", page(3, 1, 4)],
    ["overlap", page(1, 2, 4)],
    ["repeated page", first()],
    ["changed total", second({ total: 5 })],
    ["changed title", second({ text: "other" })],
    ["changed ID", second({ id: "demo-b" })],
    ["changed generation", second({ generation: 2 })],
    ["changed listing", unlisted(4)],
    ["duplicate new path", second({ files: [added(3, "file-00001"), added(4)] })],
  ]) assert.equal(assemble(first(), value)[1], false, name);
  assert.equal(assemble(second())[0], false, "a later page first");
  const removed = (number, path) => ({ id: `f${number}`, change: "deleted", oldPath: hex(path), oldMode: "100644", newPath: null, newMode: null, closed: null });
  assert.equal(assemble(page(0, 1, 2, { files: [removed(1, "same")] }), page(1, 1, 2, { files: [removed(2, "same")] }))[1], false, "duplicate old path");
  assert.equal(assemble(page(0, 2, 2, { files: [removed(1, "same"), removed(2, "same")] }))[0], false, "duplicate within a page");
});

// The assembly refuses these itself, without relying on the single-page rules.
test("assembly keeps identity and listing constant and takes nothing after completion", () => {
  for (const [name, extra] of [["ID", { id: "demo-b" }], ["generation", { generation: 2 }], ["listing", { listed: false }]]) {
    const list = createListAssembly();
    assert.ok(list.add(page(0, 2, 4)));
    assert.equal(list.add(page(2, 2, 4, extra)), false, name);
  }
  for (const value of [unlisted(2001), page(0, 0, 0)]) {
    const list = createListAssembly();
    assert.ok(list.add(value));
    assert.equal(list.add(structuredClone(value)), false);
  }
});

test("path limits: 8,192 per field and 2 MiB across the assembled list", () => {
  const long = (number, length) => added(number, String(number).padStart(5, "0") + "x".repeat(length - 5));
  assert.ok(validPage(page(0, 1, 1, { files: [long(1, 4096)] }), "demo-a", 1, 0));
  assert.equal(validPage(page(0, 1, 1, { files: [long(1, 4097)] }), "demo-a", 1, 0), false);
  const modified = number => { const file = long(number, 4096); return { ...file, change: "modified", oldPath: file.newPath, oldMode: "100644" }; };
  const fill = (total, extra) => {
    const list = createListAssembly();
    for (let after = 0; after < 128; after += 8) {
      const value = page(after, 8, total, { files: Array.from({ length: 8 }, (_, index) => modified(after + index + 1)) });
      assert.ok(validPage(value, "demo-a", 1, after));
      assert.ok(list.add(value));
    }
    return extra ? list.add(extra) : list.comparison() !== undefined;
  };
  assert.ok(fill(128), "exactly 2 MiB");
  assert.equal(fill(129, page(128, 1, 129, { files: [added(129, "z")] })), false);
});

// US-029: a modified file and its rows. Old lines 1-3 are context, 4-6 are
// deleted, new 4-6 are added, 7-9 are context, and line 20 changes.
const line = (kind, old, next, ending = "lf") => ({ kind, old, new: next, text: `line ${old ?? next}`, ending, cut: null });
const longRows = () => [
  ...[1, 2, 3].map(n => line("context", n, n)), ...[4, 5, 6].map(n => line("addition", null, n)), ...[4, 5, 6].map(n => line("deletion", n, null)),
  ...[7, 8, 9].map(n => line("context", n, n)), "gap", ...[17, 18, 19].map(n => line("context", n, n)), line("addition", null, 20), line("deletion", 20, null), line("context", 21, 21, "none"),
];
// Cut the rows into pages of the given sizes, as the backend does.
function cut(...sizes) {
  const rows = longRows();
  const total = rows.length - 1;
  let after = 0, old = 0, next = 0;
  return sizes.map(size => {
    const page = { kind: "text", total, after, outline: null, rest: 0, hunks: [] };
    let fresh = after === 0;
    for (let count = 0; count < size; count++) {
      if (rows[0] === "gap") { rows.shift(); old += 7; next += 7; fresh = true; }
      const row = rows.shift();
      if (count === 0 || fresh) page.hunks.push({ oldStart: old, oldCount: 0, newStart: next, newCount: 0, continues: !fresh, rows: [] });
      fresh = false;
      const hunk = page.hunks.at(-1);
      if (row.old !== null) { old++; if (!hunk.oldCount++) hunk.oldStart = old; }
      if (row.new !== null) { next++; if (!hunk.newCount++) hunk.newStart = next; }
      hunk.rows.push(row);
    }
    after += size;
    return page;
  });
}
const follow = (...pages) => {
  const assembly = createDetailAssembly();
  return pages.map(page => validDetail(detailReply(files[0], page), "demo-a", 1, files[0], false, page.after) && assembly.add(page));
};

test("pages that end at every position are accepted and join to the whole diff", () => {
  const [whole] = cut(18);
  assert.equal(whole.hunks.length, 2);
  const expected = whole.hunks.map(({ continues, ...hunk }) => hunk);
  for (let first = 1; first < 18; first++) {
    for (let second = 1; first + second <= 18; second++) {
      const pages = cut(first, second, ...(first + second < 18 ? [18 - first - second] : []));
      assert.ok(follow(...pages).every(Boolean), `${first} ${second}`);
      const joined = pages.reduce(joinPage, undefined);
      assert.deepEqual(joined.hunks.map(({ pieces, ...ranges }) => ({ ...ranges, rows: pieces.flat() })), expected, `${first} ${second}`);
      assert.deepEqual([joined.received, joined.total], [18, 18]);
    }
  }
});

test("the assembly gives the next position until the diff is complete", () => {
  const pages = cut(5, 13);
  const assembly = createDetailAssembly();
  assert.equal(assembly.next(), undefined);
  assert.ok(assembly.add(pages[0]));
  assert.equal(assembly.next(), 5);
  assert.ok(assembly.add(pages[1]));
  assert.equal(assembly.next(), undefined);
  assert.equal(assembly.add(pages[1]), false, "a page after the last one");
  const empty = createDetailAssembly();
  assert.ok(empty.add(text([])));
  assert.equal(empty.next(), undefined);
  assert.equal(empty.add(text([])), false);
});

test("one page of a diff is exact and echoes its position", () => {
  const good = (page, after = page.after) => validDetail(detailReply(files[0], page), "demo-a", 1, files[0], false, after);
  const [first, second] = cut(5, 13);
  assert.ok(good(first)); assert.ok(good(second));
  for (const [name, change, base = second] of [
    ["another position", page => { page.after = 4; }],
    ["more rows than the total", page => { page.total = 17; }],
    ["total above the limit", page => { page.total = limits.detailRows + 1; }],
    ["fractional total", page => { page.total = 18.5; }],
    ["missing total", page => { delete page.total; }],
    ["extra field", page => { page.extra = 1; }],
    ["no rows", page => { page.hunks = []; }],
    ["continues is not a boolean", page => { page.hunks[0].continues = 1; }],
    ["missing continues", page => { delete page.hunks[0].continues; }],
    ["a later hunk of a page continues", page => { page.hunks[1].continues = true; }],
    ["line above the limit", page => { page.hunks.splice(1); page.hunks[0].oldStart = limits.line; }],
  ]) {
    const page = structuredClone(base);
    change(page);
    assert.equal(good(page, 5), false, name);
  }
  // Only text has later pages, but any page can be unavailable.
  const closed = closedFile("large");
  assert.ok(validDetail(detailReply(closed, { kind: "unavailable", reason: "changed" }), "demo-a", 1, closed, true, 5));
  assert.ok(good({ kind: "unavailable", reason: "limit" }, 5));
  assert.equal(good({ kind: "metadata" }, 5), false);
  assert.equal(validDetail(detailReply(closed, closedDetail("large", content(600000), content(1))), "demo-a", 1, closed, false, 5), false);
  const binary = files.find(entry => entry.detail.kind === "binary");
  assert.equal(validDetail(detailReply(binary), "demo-a", 1, binary, false, 5), false);
  assert.equal(validDetail(detailReply(files[1], { ...text([]), after: 5 }), "demo-a", 1, files[1], false, 5), false, "empty page");
});

// SR-17, SR-31, T-11: each case breaks one rule, and both sides use this check.
test("malformed sequences of pages are rejected", () => {
  const shift = (hunk, by) => { hunk.oldStart += by; hunk.newStart += by; for (const row of hunk.rows) { if (row.old !== null) row.old += by; if (row.new !== null) row.new += by; } };
  const last = (page, side) => page.hunks.at(-1).rows.findLast(row => row[side] !== null);
  for (const [name, sizes, change] of [
    ["gap", [5, 13], ([, second]) => { second.after = 6; second.total = 19; }],
    ["overlap", [5, 13], ([, second]) => { second.after = 4; }],
    ["repeated page", [5, 13], pages => { pages[1] = structuredClone(pages[0]); }],
    ["changed total", [5, 6, 7], pages => { pages[1].total = 19; }],
    ["a piece that does not say that it continues", [5, 13], ([, second]) => { second.hunks[0].continues = false; }],
    ["a new hunk that says that it continues", [12, 6], ([, second]) => { second.hunks[0].continues = true; }],
    ["a first page that continues", [5, 13], ([first]) => { first.hunks[0].continues = true; }],
    ["lines skipped inside a hunk", [5, 13], ([, second]) => { second.hunks.splice(1); second.total = 18; shift(second.hunks[0], 1); }],
    ["lines repeated inside a hunk", [5, 13], ([, second]) => { second.hunks.splice(1); shift(second.hunks[0], -1); }],
    ["lines skipped on one side only", [12, 6], ([, second]) => { const [hunk] = second.hunks; hunk.oldStart++; for (const row of hunk.rows) if (row.old !== null) row.old++; }],
    ["lines repeated by a new hunk", [12, 6], ([, second]) => { shift(second.hunks[0], -8); }],
    ["a new hunk without a gap", [12, 6], ([, second]) => { shift(second.hunks[0], -7); }],
    ["rows after the end of the old side", [8, 10], ([first]) => { last(first, "old").ending = "none"; }],
    ["rows after the end of the new side", [8, 10], ([first]) => { last(first, "new").ending = "none"; }],
    ["a hunk after the end of the old side", [9, 9], ([first, second]) => { last(first, "old").ending = "none"; second.hunks.shift(); second.after = 9; }],
    ["a complete hunk without a change, before a new page", [3, 15], ([first, second]) => { second.hunks.shift(); second.total = first.total = 9; }],
    ["a complete hunk without a change, within a page", [3, 15], ([, second]) => { const [hunk] = second.hunks; hunk.rows.splice(0, 6); shift(hunk, -3); Object.assign(hunk, { oldStart: 4, oldCount: 3, newStart: 4, newCount: 3 }); }],
    ["a complete hunk without a change, at the end", [14, 4], pages => { const [, second] = pages; second.hunks[0].rows = [line("context", 19, 19)]; Object.assign(second.hunks[0], { oldCount: 1, newCount: 1 }); pages[0].total = second.total = 15; }],
  ]) {
    const pages = cut(...sizes);
    assert.ok(follow(...structuredClone(pages)).every(Boolean), `${name}: before`);
    change(pages);
    const results = follow(...pages);
    assert.ok(results.includes(false), name);
    // The page itself is valid. Only the sequence is wrong.
    for (const page of pages) assert.ok(validDetail(detailReply(files[0], page), "demo-a", 1, files[0], false, page.after), `${name}: page alone`);
  }
});

test("the sequence rules also hold between hunks of one page", () => {
  for (const [name, change] of [
    ["one side skips lines", ([, second]) => { second.oldStart++; for (const row of second.rows) if (row.old !== null) row.old++; }],
    ["a hunk without a change", ([, second]) => { second.rows.splice(3); second.oldCount = second.newCount = 3; }],
    ["a hunk after a final line", ([first]) => { first.rows.at(-1).ending = "none"; }],
  ]) {
    const [page] = cut(18);
    assert.ok(goodDetail(files[0], page));
    change(page.hunks);
    page.total = page.hunks.reduce((sum, hunk) => sum + hunk.rows.length, 0);
    assert.equal(goodDetail(files[0], page), false, name);
  }
});

// US-032: deletions come first, so the old side can end before any addition.
test("a deletion without a newline is followed by additions, on one page or the next", () => {
  const rows = [line("deletion", 1, null), line("deletion", 2, null, "none"), line("addition", null, 1), line("addition", null, 2)];
  const page = (after, continues, oldStart, oldCount, newStart, newCount, end) =>
    ({ kind: "text", total: 4, after, outline: null, rest: 0, hunks: [{ oldStart, oldCount, newStart, newCount, continues, rows: rows.slice(after, end) }] });
  assert.ok(follow(page(0, false, 1, 2, 1, 2, 4)).every(Boolean), "one page");
  assert.ok(follow(page(0, false, 1, 2, 0, 0, 2), page(2, true, 2, 0, 1, 2, 4)).every(Boolean), "split after the last deletion");
  assert.ok(follow(page(0, false, 1, 1, 0, 0, 1), page(1, true, 2, 1, 1, 2, 4)).every(Boolean), "split between the deletions");
  assert.ok(follow(page(0, false, 1, 2, 1, 1, 3), page(3, true, 2, 0, 2, 1, 4)).every(Boolean), "split between the additions");
});

// US-036, SR-31, T-11: a shortened row says how many bytes are missing.
test("the sizes of a shortened row must describe one long line", () => {
  // A context row needs a change after it.
  const row = (shown, cut, kind = "deletion") => goodDetail(files[0], text([kind === "context" ?
    { oldStart: 1, oldCount: 1, newStart: 1, newCount: 2, rows: [{ kind, old: 1, new: 1, text: shown, ending: "lf", cut }, line("addition", null, 2)] } :
    { oldStart: 1, oldCount: 1, newStart: 0, newCount: 0, rows: [{ kind, old: 1, new: null, text: shown, ending: "lf", cut }] }]));
  const cut = (before, after) => ({ before, after });
  const part = "x".repeat(limits.cutText);
  assert.equal(limits.cutText, 512);
  for (const [name, shown, value, kind] of [
    ["complete", "x".repeat(4096), null],
    ["end missing", part, cut(0, 3585)],
    ["start missing", part, cut(3585, 0)],
    ["both missing", part, cut(1000, 2585)],
    ["one byte shown", "x", cut(4096, 0)],
    ["size in bytes, not characters", "é".repeat(256), cut(0, 3585)],
    ["longest line", part, cut(100, 4 * mib - 612)],
    ["context", part, cut(0, 3585), "context"],
  ]) assert.ok(row(shown, value, kind), name);
  for (const [name, shown, value, kind] of [
    ["complete above the limit", "x".repeat(4097), null],
    ["missing", "x", undefined],
    ["not an object", part, 3585],
    ["an array", part, [0, 3585]],
    ["one size", part, { before: 3585 }],
    ["extra field", part, { ...cut(0, 3585), extra: 0 }],
    ["negative", part, cut(-1, 3586)],
    ["fraction", part, cut(0.5, 3584.5)],
    ["text as a size", part, cut("0", 3585)],
    ["no size", part, cut(null, 3585)],
    ["nothing shown", "", cut(0, 5000)],
    ["too much shown", part + "x", cut(0, 5000)],
    ["too many bytes shown", "é".repeat(256) + "x", cut(0, 5000)],
    ["a line that is not long", part, cut(0, 3584)],
    ["nothing missing", "x", cut(0, 0)],
    ["a line above 4 MiB", part, cut(100, 4 * mib - 611)],
    ["a context row from the middle", part, cut(1, 3585), "context"],
  ]) assert.equal(row(shown, value, kind), false, name);
  const { cut: _, ...earlier } = line("deletion", 1, null);
  assert.equal(goodDetail(files[0], text([{ oldStart: 1, oldCount: 1, newStart: 0, newCount: 0, rows: [earlier] }])), false, "a row of version 6");
});

// docs/API.md is the contract. The backend runs the same examples in demo_rpc.rs,
// and the refresh examples in repository_session/tests/refresh.rs.
test("API document: the examples are valid and the limits are the real ones", async () => {
  const document = await readFile(new URL("../docs/API.md", import.meta.url), "utf8");
  const blocks = [...document.matchAll(/^```json (\w+)\n(.*?)^```$/gms)].map(([, label, json]) => [label, JSON.parse(json)]);
  const listed = blocks.find(([label, value]) => label === "reply" && value.result.files)[1].result.files;
  let request;
  let checked = 0;
  let refreshes = 0;
  let contexts = 0;
  for (const [label, value] of blocks) {
    if (label === "limits") assert.deepEqual(value, limits);
    else if (label === "request") {
      assert.ok(validRequest(value), JSON.stringify(value));
      request = value;
    } else if (label === "refresh_request") {
      assert.ok(validRequest(value) && value.op === "diff:refresh", JSON.stringify(value));
      request = value;
    } else if (label === "refresh_reply") {
      assert.ok(validReply(value, request), JSON.stringify(value));
      refreshes++;
    } else if (label === "context_request") {
      assert.ok(validRequest(value) && value.op === "context:read", JSON.stringify(value));
      request = value;
    } else if (label === "context_reply") {
      assert.ok(validReply(value, request, undefined, { start: 1, end: 600, offset: 0, last: false }), JSON.stringify(value));
      contexts++;
    } else if (label === "review") {
      assert.ok(value.v === 11 && value.comments.length <= limits.comments && new TextEncoder().encode(JSON.stringify(value)).length <= limits.reviewBytes);
      for (const { text, ...place } of value.comments) assert.ok(validChoose({ v: 1, kind: "choose", ...place }) && text !== "");
    } else if (label === "unavailable") {
      const file = listed.find(file => file.id === "f7");
      assert.ok(validDetail(detailReply(file, value), "demo-a", 1, file, false, 0));
    } else {
      assert.equal(label, "reply");
      assert.ok(validReply(value, request, listed.find(file => file.id === request.fileId)), JSON.stringify(value));
      checked++;
    }
  }
  assert.equal(checked, 12);
  assert.deepEqual([refreshes, contexts], [2, 2]);
  assert.equal(blocks.length, 35);
});

test("a comparison ID is a demo name or 32 lowercase hexadecimal digits", () => {
  const session = comparison => validSession({ comparison, generation: 1, scopes: ["session:read", "diff:read"] });
  const request = resource => validRequest({ v: 11, id: 2, op: "diff:manifest", resource, generation: 1, after: 0 });
  const id = "0123456789abcdef".repeat(2);
  for (const good of ["demo-a", "demo-b", id]) assert.ok(session(good) && request(good), good);
  for (const bad of ["demo-c", "demo-a ", id.toUpperCase(), id.slice(1), id + "0", id + "\n", "\n" + id, "g" + id.slice(1), id.replace("0", "\u0660"), "", null, 1, [id]]) {
    assert.equal(session(bad), false, String(bad));
    assert.equal(request(bad), false, String(bad));
  }
  assert.ok(validPage({ ...demo(), id }, id, 1, 0));
  assert.equal(validPage({ ...demo(), id }, id.replace("0", "1"), 1, 0), false, "another comparison");
  assert.ok(validDetail({ ...detailReply(files[0]), id }, id, 1, files[0], false, 0));
  assert.equal(validDetail({ ...detailReply(files[0]), id }, "demo-a", 1, files[0], false, 0), false);
});

test("a comparison description of 512 bytes is the longest", () => {
  const list = text => validPage({ ...demo(), text }, "demo-a", 1, 0);
  assert.ok(list("\u2192".repeat(170) + "ab"));
  assert.equal(list("\u2192".repeat(171)), false);
});

// US-033, SR-17, SR-40.
test("a session without a review has at most the four known scopes, once each", () => {
  const session = scopes => validSession({ comparison: "demo-a", generation: 1, scopes });
  const all = ["session:read", "diff:read", "context:read", "diff:refresh"];
  assert.ok(session(all) && session(all.slice(0, 2)) && session([]));
  for (const scopes of [[...all, "diff:read"], ["diff:refresh", "diff:refresh"], ["diff:write"], [...all, "diff:write"]]) assert.equal(session(scopes), false, scopes.join());
});

const refresh = (generation = 1) => ({ v: 11, id: 4, op: "diff:refresh", resource: "demo-a", generation });

// US-073. SR-44, SR-47; TR-01.
test("only a session that can send feedback says how long it lasts", () => {
  const scopes = ["session:read", "diff:read", "context:read", "review:send"];
  const session = change => validSession({ comparison: "demo-a", generation: 1, scopes, review: { remaining: 7200 }, ...change });
  assert.ok(session({}) && session({ review: { remaining: 0 } }) && session({ review: { remaining: limits.sessionSeconds } }));
  for (const review of [undefined, null, {}, 7200, [], { remaining: -1 }, { remaining: 1.5 }, { remaining: "1" }, { remaining: limits.sessionSeconds + 1 }, { remaining: 1, more: 1 }]) {
    assert.equal(session({ review }), false, JSON.stringify(review));
  }
  assert.equal(validSession({ comparison: "demo-a", generation: 1, scopes }), false, "without the time");
  assert.equal(session({ scopes: scopes.slice(0, 3) }), false, "without the scope");
  assert.equal(session({ scopes: [...scopes, "diff:refresh"] }), false, "never with a refresh");
});

test("the messages about comments have only lines, within the limits", () => {
  const place = { fileId: "f1", side: "new", first: 5, last: 5 };
  const choose = change => validChoose({ v: 1, kind: "choose", ...place, ...change });
  const comments = (...places) => validComments({ v: 1, kind: "comments", places });
  assert.ok(choose({}) && choose({ side: "old", last: 4 + limits.commentLines }) && comments() && comments(place));
  for (const change of [{ v: 2 }, { kind: "comments" }, { fileId: "f0" }, { fileId: "f1 " }, { fileId: null }, { side: "both" }, { first: 0 }, { first: 6 }, { first: 5.5 },
    { last: 5 + limits.commentLines }, { last: "5" }, { first: limits.line + 1, last: limits.line + 1 }, { text: "a comment" }]) {
    assert.equal(choose(change), false, JSON.stringify(change));
    if (!("v" in change || "kind" in change)) assert.equal(comments({ ...place, ...change }), false, JSON.stringify(change));
  }
  assert.ok(comments(...Array(limits.comments).fill(place)));
  assert.equal(comments(...Array(limits.comments + 1).fill(place)), false);
  assert.equal(validComments({ v: 1, kind: "comments", places: [place], text: "" }), false);
  assert.equal(validComments({ v: 1, kind: "comments", places: { length: 0 } }), false);
});

test("a line that is shown as text has its hidden characters written out", () => {
  assert.equal(displayLine("a\tb\u202e\u001b[2J\r"), "a\tb\\u{202e}\\u{1b}[2J\\u{d}");
  assert.equal(displayLine("a \\ é 한"), "a \\ é 한");
});

test("a refresh request has only the current generation", () => {
  assert.ok(validRequest(refresh()) && validRequest(refresh(limits.generation - 1)));
  for (const change of [{ generation: 0 }, { generation: limits.generation }, { generation: "1" }, { resource: null }, { resource: "other" }, { after: 0 }, { base: "HEAD" }, { v: 9 }]) {
    assert.equal(validRequest({ ...refresh(), ...change }), false, JSON.stringify(change));
  }
  const { generation: _, ...missing } = refresh();
  assert.equal(validRequest(missing), false);
});

test("a refresh reply has the next generation only after a success", () => {
  const reply = (outcome, generation, extra = {}, request = refresh(3)) => validReply({ v: 11, id: 4, result: { id: "demo-a", generation, outcome, ...extra } }, request);
  assert.ok(reply("refreshed", 4));
  for (const generation of [1, 2, 3, 5, 0, -1, "4", 4.5, null]) assert.equal(reply("refreshed", generation), false, `refreshed ${generation}`);
  for (const outcome of ["changed", "limit", "unsupported", "unreadable"]) {
    assert.ok(reply(outcome, 3), outcome);
    for (const generation of [2, 4, "3", null]) assert.equal(reply(outcome, generation), false, `${outcome} ${generation}`);
  }
  for (const outcome of ["denied", "Refreshed", "", "toString", null, undefined, ["refreshed"], 1]) {
    for (const generation of [3, 4]) assert.equal(reply(outcome, generation), false, String(outcome));
  }
  assert.equal(reply("refreshed", 4, { reason: "path" }), false, "additional field");
  assert.equal(reply("refreshed", 4, { id: "demo-b" }), false, "another comparison");
  assert.equal(validReply({ v: 11, id: 4, result: { id: "demo-a", generation: 4 } }, refresh(3)), false, "no outcome");
  assert.equal(validReply({ v: 11, id: 5, result: { id: "demo-a", generation: 4, outcome: "refreshed" } }, refresh(3)), false, "another request");
});

// US-041. Three lines change in a file of 200 lines, and one more is new.
const context = (old, next) => ({ kind: "context", old, new: next, text: `line ${old}`, ending: "lf", cut: null });
const insertion = (next, extra = {}) => ({ kind: "addition", old: null, new: next, text: "new", ending: "lf", cut: null, ...extra });
const hunk = (old, next, count = 1) => ({ oldStart: old, oldCount: 2, newStart: next, newCount: 2 + count, continues: false,
  rows: [context(old, next), ...Array.from({ length: count }, (_, index) => insertion(next + 1 + index)), context(old + 1, next + 1 + count)] });
const gapPage = (extra = {}) => ({ kind: "text", total: 7, after: 0, outline: null, rest: 40, hunks: [hunk(21, 21), hunk(61, 62)], ...extra });
const assembled = (...pages) => { const assembly = createDetailAssembly(); assert.ok(pages.every(page => assembly.add(page))); return assembly; };

test("the assembly knows the gaps, and the last one only when the diff is complete", () => {
  const whole = assembled(gapPage({ total: 6 }));
  const first = { start: 1, end: 20, offset: 0, last: false };
  const second = { start: 24, end: 61, offset: -1, last: false };
  const last = { start: 65, end: 104, offset: -2, last: true };
  for (const [gap, count] of [[first, 20], [second, 38], [last, 40]]) {
    assert.deepEqual(whole.gap(gap.start, count), gap);
    assert.deepEqual(whole.gap(gap.end, 1), gap);
    assert.equal(whole.gap(gap.start - 1, 1), undefined);
    assert.equal(whole.gap(gap.end + 1, 1), undefined);
    assert.equal(whole.gap(gap.start, count + 1), undefined);
    assert.equal(whole.gap(gap.start - 1, count + 1), undefined);
  }
  const partial = assembled(gapPage());
  assert.deepEqual(partial.gap(24, 38), second);
  assert.equal(partial.gap(65, 1), undefined, "more rows can follow");
  // A hunk that continues on the next page has no gap in it.
  const pieces = assembled(gapPage({ total: 4, rest: 0, hunks: [hunk(21, 21)] }), { kind: "text", total: 4, after: 3, outline: null, rest: 0, hunks: [{ oldStart: 23, oldCount: 1, newStart: 24, newCount: 1, continues: true, rows: [context(23, 24)] }] });
  assert.equal(pieces.gap(24, 1), undefined);
  assert.equal(pieces.gap(25, 1), undefined, "no rest");
});

test("the lines after the last hunk are the same on every page and can exist", () => {
  const first = gapPage({ total: 6, hunks: [hunk(21, 21)] });
  const second = { ...gapPage({ total: 6, hunks: [hunk(61, 62)] }), after: 3 };
  const joins = page => { const assembly = createDetailAssembly(); return assembly.add(first) && assembly.add(page); };
  assert.ok(joins(second));
  assert.equal(joins({ ...second, rest: 39 }), false);
  const file = files[0];
  const alone = detail => validDetail(detailReply(file, detail), "demo-a", 1, file, false, 0) && createDetailAssembly().add(detail);
  assert.ok(alone(gapPage({ total: 6 })));
  for (const rest of [-1, 0.5, "1", null, undefined, limits.line + 1, limits.line - 63]) assert.equal(alone(gapPage({ total: 6, rest })), false, String(rest));
  assert.ok(alone(gapPage({ total: 6, rest: limits.line - 64 })));
  const ended = gapPage({ total: 6 });
  ended.hunks[1].rows[2] = { ...ended.hunks[1].rows[2], ending: "none" };
  assert.equal(alone(ended), false, "nothing follows the end of the file");
  assert.ok(alone({ ...ended, rest: 0 }));
  const empty = files.find(file => file.oldPath === null && file.detail.kind === "text");
  const addition = empty.detail;
  assert.ok(validDetail(detailReply(empty, addition), "demo-a", 1, empty, false, 0));
  assert.equal(validDetail(detailReply(empty, { ...addition, rest: 1 }), "demo-a", 1, empty, false, 0), false, "an added file");
});

const ask = (extra = {}) => ({ v: 11, id: 6, op: "context:read", resource: "demo-a", generation: 1, fileId: "f1", open: false, start: 24, count: 5, edge: "start", ...extra });

test("a request for unchanged lines is exact and bounded", () => {
  assert.ok(validRequest(ask()) && validRequest(ask({ edge: "end", open: true, start: limits.line, count: limits.contextLines })) && validRequest(ask({ count: 1, start: 1 })));
  for (const change of [{ start: 0 }, { start: limits.line + 1 }, { start: "1" }, { start: 1.5 }, { count: 0 }, { count: 501 }, { count: -1 }, { count: NaN }, { edge: "both" }, { edge: null }, { edge: undefined }, { open: 1 }, { fileId: "f0" }, { fileId: "f2001" }, { path: "x" }, { after: 0 }, { generation: 0 }, { resource: null }]) {
    assert.equal(validRequest(ask(change)), false, JSON.stringify(change));
  }
});

test("a reply has exactly the requested lines, or fewer from the edge", () => {
  const gap = { start: 24, end: 61, offset: -1, last: false };
  const rows = (from, count) => Array.from({ length: count }, (_, index) => context(from + index - 1, from + index));
  const lines = rows => ({ kind: "lines", rows });
  const reply = (context, extra = {}) => ({ v: 11, id: 6, result: { id: "demo-a", generation: 1, fileId: "f1", start: 24, context, ...extra } });
  const valid = (value, request = ask(), hidden = gap) => validReply(value, request, undefined, hidden ?? undefined);
  assert.ok(valid(reply(lines(rows(24, 5)))));
  assert.ok(valid(reply(lines(rows(24, 3)))));
  assert.ok(valid(reply(lines(rows(26, 3))), ask({ edge: "end" })));
  for (const [name, value, request, hidden] of [
    ["other edge", lines(rows(26, 3))],
    ["other edge", lines(rows(24, 3)), ask({ edge: "end" })],
    ["a hole", lines([...rows(24, 2), ...rows(27, 2)])],
    ["too many", lines(rows(24, 6))],
    ["none", lines([])],
    ["repeated", lines([...rows(24, 2), ...rows(25, 2)])],
    ["shifted", lines(rows(25, 4))],
    ["wrong old numbers", lines(rows(24, 5).map(row => ({ ...row, old: row.new })))],
    ["a changed row", lines([insertion(24)])],
    ["another field", lines(rows(24, 1).map(row => ({ ...row, path: "x" })))],
    ["a line ending in the text", lines([{ ...context(23, 24), text: "a\nb" }])],
    ["cut before its beginning", lines([{ ...context(23, 24), text: "x".repeat(512), cut: { before: 1, after: 5000 } }])],
    ["the end of the file inside it", lines([...rows(24, 4), { ...context(27, 28), ending: "none" }])],
    ["no gap", lines(rows(24, 5)), ask(), null],
    ["outside the gap", lines(rows(24, 5)), ask(), { ...gap, end: 27 }],
    ["before the gap", lines(rows(24, 5)), ask(), { ...gap, start: 25 }],
    ["no wait", { kind: "wait", seconds: 0 }],
    ["part of a second", { kind: "wait", seconds: 1.5 }],
    ["too long", { kind: "wait", seconds: 301 }],
    ["wait with a reason", { kind: "wait", seconds: 5, reason: "limit" }],
    ["changed without open", { kind: "unavailable", reason: "changed" }],
    ["unknown reason", { kind: "unavailable", reason: "denied" }],
    ["unknown kind", { kind: "metadata" }],
    ["nothing", null],
  ]) assert.equal(valid(reply(value), request, hidden), false, name);
  for (const extra of [{ start: 25 }, { fileId: "f2" }, { generation: 2 }, { id: "demo-b" }, { path: "x" }]) assert.equal(valid(reply(lines(rows(24, 5)), extra)), false, JSON.stringify(extra));
  assert.ok(valid(reply(lines([{ ...context(23, 24), text: "x".repeat(512), cut: { before: 0, after: 5000 } }]))));
  for (const seconds of [1, 300]) assert.ok(valid(reply({ kind: "wait", seconds })));
  assert.ok(valid(reply({ kind: "unavailable", reason: "limit" })));
  for (const reason of ["changed", "unreadable"]) assert.ok(valid(reply({ kind: "unavailable", reason }), ask({ open: true })));
  const end = { start: 24, end: 28, offset: -1, last: true };
  const final = lines([...rows(24, 4), { ...context(27, 28), ending: "none" }]);
  assert.ok(valid(reply(final), ask(), end));
  assert.equal(valid(reply(final), ask(), { ...end, end: 29 }), false);
});
