// Protocol v11. Keep independent of UI and transport.
import type { ShownContext } from "./context";

// A demo name, or 32 lowercase hexadecimal digits for a repository.
export type ComparisonId = string;
export type Mode = "100644" | "100755" | "120000" | "160000";
export type Change = "added" | "deleted" | "modified" | "renamed" | "mode-changed" | "type-changed";
// The bytes of a long line that are not shown on each side of its text.
export type Cut = { before: number; after: number };
export type Row = { kind: "context" | "addition" | "deletion"; old: number | null; new: number | null; text: string; ending: "lf" | "crlf" | "none"; cut: Cut | null };
export type Hunk = { oldStart: number; oldCount: number; newStart: number; newCount: number; continues: boolean; rows: Row[] };
// The first and last line on one side.
export type Span = { start: number; end: number };
export type Counts = { deletions: number; additions: number };
export type ChangedFunction = Counts & { change: "added" | "removed" | "changed"; name: string; container: string; old: Span | null; new: Span | null };
export type Outline = { functions: ChangedFunction[]; other: Counts };
// One page of a text diff. Each hunk describes only its rows on this page. Only
// the first page can have an outline. `rest` is the number of unchanged lines
// after the last hunk of the complete diff.
export type TextPage = { kind: "text"; total: number; after: number; outline: Outline | null; rest: number; hunks: Hunk[] };
export type ClosedReason = "lockfile" | "large" | "deferred";
// The recorded size and object ID of one side.
export type Content = { size: number; oid: string };
export type Reason = "limit" | "changed" | "unreadable";
export type Detail = TextPage | { kind: "metadata" } |
  { kind: "binary"; old: Content | null; new: Content | null } |
  { kind: "closed"; reason: ClosedReason; old: Content | null; new: Content | null; openable: boolean } |
  { kind: "unavailable"; reason: Reason } |
  { kind: "symlink" | "gitlink"; old: string | null; new: string | null };
export type FileChange = { id: string; change: Change; oldPath: string | null; newPath: string | null; oldMode: Mode | null; newMode: Mode | null; closed: ClosedReason | null };
export type Comparison = { id: ComparisonId; text: string; generation: number; listed: boolean; total: number; files: FileChange[] };
export type ListPage = Comparison & { after: number };
export type Progress = { received: number; total: number };
// Only a session with `review:send` has `review`: the seconds until it ends.
export type Session = { comparison: ComparisonId; generation: number; scopes: ("session:read" | "diff:read" | "context:read" | "diff:refresh" | "review:send")[]; review?: { remaining: number } };
export type RefreshFailure = "changed" | "limit" | "unsupported" | "unreadable";
export type RefreshOutcome = "refreshed" | RefreshFailure;
export type RefreshReply = { id: ComparisonId; generation: number; outcome: RefreshOutcome };
export type DetailReply = { id: ComparisonId; generation: number; fileId: string; detail: Detail };
// The end of a range that touches rows already shown.
export type Edge = "start" | "end";
export type Context = { kind: "lines"; rows: Row[] } | { kind: "wait"; seconds: number } | { kind: "unavailable"; reason: Reason };
export type ContextReply = { id: ComparisonId; generation: number; fileId: string; start: number; context: Context };
type ContextRequest = { v: 11; id: number; op: "context:read"; resource: ComparisonId; generation: number; fileId: string; open: boolean; start: number; count: number; edge: Edge };
export type Request = { v: 11; id: number; op: "session:read"; resource: null } |
  { v: 11; id: number; op: "diff:manifest"; resource: ComparisonId; generation: number; after: number } |
  { v: 11; id: number; op: "diff:detail"; resource: ComparisonId; generation: number; fileId: string; open: boolean; after: number } |
  { v: 11; id: number; op: "diff:refresh"; resource: ComparisonId; generation: number } | ContextRequest;

export const limits = { files: 2000, total: 65536, pathBytes: 2 * 1024 * 1024, hunks: 128, rows: 2048, detailRows: 262144, functions: 200, functionName: 256, outlineBytes: 64 * 1024, textBytes: 256 * 1024, responseBytes: 256 * 1024, contextLines: 500, contextWait: 300, reviewBytes: 64 * 1024, comments: 100, commentBytes: 4000, commentLines: 200, sessionSeconds: 86400, line: 131072, field: 4096, cutText: 512, largeBytes: 512 * 1024, openBytes: 4 * 1024 * 1024, path: 8192, generation: 2147483647 } as const;
const encoder = new TextEncoder();
const modes = ["100644", "100755", "120000", "160000"];
const changes = ["added", "deleted", "modified", "renamed", "mode-changed", "type-changed"];
const closedReasons = ["lockfile", "large", "deferred"];
const scopes = ["session:read", "diff:read", "context:read", "diff:refresh", "review:send"];
const reasons = ["limit", "changed", "unreadable"];
const refreshFailures = ["changed", "limit", "unsupported", "unreadable"];

export function exact(value: unknown, keys: string[]): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value) &&
    Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value, key));
}
function oneOf(value: unknown, choices: string[]): value is string {
  return typeof value === "string" && choices.includes(value);
}
function integer(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max;
}
export function byteLength(text: string) { return encoder.encode(text).length; }
function family(mode: unknown) {
  return mode === "100644" || mode === "100755" ? "regular" : mode;
}
export function validComparisonId(value: unknown): value is ComparisonId {
  return typeof value === "string" && /^(?:demo-[ab]|[0-9a-f]{32})(?![\s\S])/.test(value);
}
function boundedArray(value: unknown, maximum: number): value is unknown[] {
  if (!Array.isArray(value) || value.length > maximum || Object.keys(value).length !== value.length) return false;
  for (let i = 0; i < value.length; i++) if (!Object.hasOwn(value, i)) return false;
  return true;
}
export function validSession(value: unknown): value is Session {
  const review = value !== null && typeof value === "object" && Object.hasOwn(value, "review");
  return exact(value, ["comparison", "scopes", "generation", ...review ? ["review"] : []]) && validComparisonId(value.comparison) &&
    integer(value.generation, 1, limits.generation) &&
    boundedArray(value.scopes, scopes.length) &&
    new Set(value.scopes).size === value.scopes.length &&
    value.scopes.every(scope => oneOf(scope, scopes)) &&
    value.scopes.includes("review:send") === review &&
    (!review || (exact(value.review, ["remaining"]) && integer(value.review.remaining, 0, limits.sessionSeconds) && !value.scopes.includes("diff:refresh")));
}

// US-073: the lines of one comment, on one side of one file.
export type Place = { fileId: string; side: "old" | "new"; first: number; last: number };
// The two messages of the channel that are no part of an RPC. The viewer names
// the lines that a person chose, and the host answers which lines have a comment.
export type ChooseMessage = Place & { v: 1; kind: "choose" };
export type CommentsMessage = { v: 1; kind: "comments"; places: Place[] };

export function validPlace(value: Record<string, unknown>): boolean {
  return validFileId(value.fileId) && oneOf(value.side, ["old", "new"]) && integer(value.first, 1, limits.line) &&
    integer(value.last, value.first, Math.min(limits.line, value.first + limits.commentLines - 1));
}
const placeKeys = ["fileId", "side", "first", "last"];
export function validChoose(value: unknown): value is ChooseMessage {
  return exact(value, ["v", "kind", ...placeKeys]) && value.v === 1 && value.kind === "choose" && validPlace(value);
}
export function validComments(value: unknown): value is CommentsMessage {
  return exact(value, ["v", "kind", "places"]) && value.v === 1 && value.kind === "comments" &&
    boundedArray(value.places, limits.comments) && value.places.every(place => exact(place, placeKeys) && validPlace(place));
}

class Budget {
  rows = 0;
  textBytes = 0;

  text(value: unknown, max: number = limits.field): value is string {
    if (typeof value !== "string" || value.length > max || /[\uD800-\uDFFF]/u.test(value)) return false;
    const bytes = byteLength(value);
    this.textBytes += bytes;
    return bytes <= max && this.textBytes <= limits.textBytes;
  }
  hex(value: unknown, allowEmpty = false, max: number = limits.field): value is string {
    return this.text(value, max) && (allowEmpty || value.length > 0) && value.length % 2 === 0 && !/[^0-9a-f]/.test(value);
  }
}

function validateSpan(span: unknown): span is Span {
  return exact(span, ["start", "end"]) && integer(span.start, 1, limits.line) && integer(span.end, span.start, limits.line);
}

function validateName(value: unknown): value is string {
  return typeof value === "string" && value.length <= limits.functionName && !/[\uD800-\uDFFF]/u.test(value) && byteLength(value) <= limits.functionName;
}

const lines = (span: Span | null) => span ? span.end - span.start + 1 : 0;

function validateCounts(counts: Record<string, unknown>, deletions: number, additions: number): boolean {
  return integer(counts.deletions, 0, deletions) && integer(counts.additions, 0, additions);
}

function validateFunction(value: unknown): value is ChangedFunction {
  if (!exact(value, ["change", "name", "container", "old", "new", "deletions", "additions"]) ||
      !validateName(value.name) || value.name === "" || !validateName(value.container)) return false;
  const { change, old, new: next } = value;
  if (!oneOf(change, ["added", "removed", "changed"]) ||
      (change === "added" ? old !== null : !validateSpan(old)) ||
      (change === "removed" ? next !== null : !validateSpan(next))) return false;
  return validateCounts(value, lines(old as Span | null), lines(next as Span | null)) &&
    (value.deletions as number) + (value.additions as number) > 0;
}

// The closest function around each one in one version, or nothing if two ranges
// cross or share a first or last line, or if one is inside a function that was
// added or removed, which is not divided.
function around(functions: ChangedFunction[], side: "old" | "new"): (number | undefined)[] | undefined {
  const order = functions.map((_, index) => index).filter(index => functions[index][side])
    .sort((a, b) => functions[a][side]!.start - functions[b][side]!.start);
  const open: number[] = [];
  const result: (number | undefined)[] = [];
  for (const index of order) {
    const { start, end } = functions[index][side]!;
    while (open.length > 0 && functions[open[open.length - 1]][side]!.end < start) open.pop();
    const outer = open[open.length - 1];
    if (outer !== undefined && (functions[outer].change !== "changed" || start === functions[outer][side]!.start || end >= functions[outer][side]!.end)) return undefined;
    result[index] = outer;
    open.push(index);
  }
  return result;
}

// The outline alone. How it fits the rows is checked in createDetailAssembly.
function validateOutline(outline: unknown): outline is Outline {
  if (!exact(outline, ["functions", "other"]) || !boundedArray(outline.functions, limits.functions) || outline.functions.length === 0 ||
      !exact(outline.other, ["deletions", "additions"]) || !validateCounts(outline.other, limits.line, limits.line) ||
      !outline.functions.every(validateFunction)) return false;
  const functions = outline.functions as ChangedFunction[];
  // The name has no space, so nothing else gives the same text.
  if (new Set(functions.map(({ name, container }) => `${name} ${container}`)).size !== functions.length) return false;
  // The order of the diff is the order of the new first lines.
  const starts = functions.flatMap(value => value.new?.start ?? []);
  if (starts.some((start, index) => index > 0 && start <= starts[index - 1])) return false;
  const old = around(functions, "old");
  const next = around(functions, "new");
  // A function in both versions is inside the same one in both.
  return old !== undefined && next !== undefined &&
    functions.every((value, index) => value.change !== "changed" || old[index] === next[index]) &&
    encoder.encode(JSON.stringify(outline)).length <= limits.outlineBytes;
}

// One page of a text diff, and each hunk alone. Rules that span hunks and pages
// are in createDetailAssembly.
function validateText(detail: unknown, after: number, budget: Budget, oldAbsent: boolean, newAbsent: boolean): detail is TextPage {
  if (!exact(detail, ["kind", "total", "after", "outline", "rest", "hunks"]) || detail.kind !== "text" ||
      !integer(detail.total, 0, limits.detailRows) || detail.after !== after || !boundedArray(detail.hunks, limits.hunks) ||
      !integer(detail.rest, 0, oldAbsent || newAbsent ? 0 : limits.line) ||
      (detail.outline !== null && (after !== 0 || oldAbsent || newAbsent || !validateOutline(detail.outline)))) return false;
  // Only an empty file that was added or deleted has no rows.
  if (detail.hunks.length === 0) return detail.total === 0 && after === 0 && (oldAbsent || newAbsent);
  return detail.hunks.every((hunk, index) => validateHunk(hunk, budget, oldAbsent, newAbsent) && (index === 0 || !hunk.continues)) &&
    after + budget.rows <= detail.total;
}

const linesBefore = (start: number, count: number) => start - (count > 0 ? 1 : 0);

// Only a line above the field limit is shortened, and context rows, which are
// never compared, from their beginning.
function validateCut(cut: unknown, kind: string, text: string): cut is Cut | null {
  if (cut === null) return true;
  if (!exact(cut, ["before", "after"]) || !integer(cut.before, 0, limits.openBytes) || !integer(cut.after, 0, limits.openBytes)) return false;
  const shown = byteLength(text);
  return integer(shown, 1, limits.cutText) && integer(cut.before + shown + cut.after, limits.field + 1, limits.openBytes) &&
    (kind !== "context" || cut.before === 0);
}

// Everything about a row except its line numbers.
function validateRow(row: unknown, budget: Budget): row is Row {
  return exact(row, ["kind", "old", "new", "text", "ending", "cut"]) &&
    oneOf(row.kind, ["context", "addition", "deletion"]) &&
    oneOf(row.ending, ["lf", "crlf", "none"]) &&
    budget.text(row.text) && !/[\n\0]/.test(row.text) && validateCut(row.cut, row.kind, row.text);
}

function validateHunk(hunk: unknown, budget: Budget, oldAbsent: boolean, newAbsent: boolean): hunk is Hunk {
  if (!exact(hunk, ["oldStart", "oldCount", "newStart", "newCount", "continues", "rows"]) || typeof hunk.continues !== "boolean" ||
      !integer(hunk.oldStart, 0, limits.line) || !integer(hunk.newStart, 0, limits.line) ||
      !integer(hunk.oldCount, 0, limits.rows) || !integer(hunk.newCount, 0, limits.rows) ||
      !boundedArray(hunk.rows, limits.rows - budget.rows) || hunk.rows.length === 0) return false;
  if ((hunk.oldCount > 0 && hunk.oldStart === 0) || (hunk.newCount > 0 && hunk.newStart === 0) ||
      (oldAbsent && (hunk.oldCount !== 0 || hunk.oldStart !== 0)) ||
      (newAbsent && (hunk.newCount !== 0 || hunk.newStart !== 0))) return false;
  const oldEnd = linesBefore(hunk.oldStart, hunk.oldCount) + hunk.oldCount;
  const newEnd = linesBefore(hunk.newStart, hunk.newCount) + hunk.newCount;
  if (oldEnd > limits.line || newEnd > limits.line) return false;
  let old = oldEnd - hunk.oldCount;
  let next = newEnd - hunk.newCount;
  let oldFinished = false;
  let newFinished = false;
  budget.rows += hunk.rows.length;
  for (const row of hunk.rows) {
    if (!validateRow(row, budget)) return false;
    if (row.kind === "addition") {
      if (row.old !== null) return false;
    } else {
      if (oldFinished || row.old !== ++old) return false;
      oldFinished = row.ending === "none";
    }
    if (row.kind === "deletion") {
      if (row.new !== null) return false;
    } else {
      if (newFinished || row.new !== ++next) return false;
      newFinished = row.ending === "none";
    }
  }
  return old === oldEnd && next === newEnd;
}

function validateFile(value: unknown, budget: Budget): value is FileChange {
  if (!exact(value, ["id", "change", "oldPath", "newPath", "oldMode", "newMode", "closed"]) ||
      !budget.text(value.id, 32) || !validFileId(value.id) || !oneOf(value.change, changes)) return false;
  const { oldPath, newPath, oldMode, newMode, change } = value;
  const oldAbsent = oldPath === null;
  const newAbsent = newPath === null;
  if ((oldAbsent ? oldMode !== null : !budget.hex(oldPath, false, limits.path) || !oneOf(oldMode, modes)) ||
      (newAbsent ? newMode !== null : !budget.hex(newPath, false, limits.path) || !oneOf(newMode, modes)) ||
      (oldAbsent && newAbsent)) return false;
  if (oldAbsent !== (change === "added") || newAbsent !== (change === "deleted")) return false;
  if (!oldAbsent && !newAbsent) {
    if ((change === "renamed") !== (oldPath !== newPath) ||
        (change === "type-changed") !== (family(oldMode) !== family(newMode)) ||
        (change === "mode-changed" && oldMode === newMode)) return false;
  }
  if (value.closed === null) return true;
  // Only a detail that needs content can be closed, and only a file is a lockfile.
  const kind = family(oldMode ?? newMode);
  return oneOf(value.closed, closedReasons) && oneOf(change, ["added", "deleted", "modified"]) &&
    (kind === "regular" || (kind === "120000" && value.closed !== "lockfile"));
}

function validateOid(value: unknown, budget: Budget): value is string {
  return budget.text(value, 40) && /^[0-9a-f]{40}$/.test(value);
}

function validateContent(value: unknown, absent: boolean, maximum: number, budget: Budget): value is Content | null {
  if (absent) return value === null;
  return exact(value, ["size", "oid"]) && integer(value.size, 0, maximum) && validateOid(value.oid, budget);
}

function validateClosed(detail: unknown, file: FileChange, budget: Budget): boolean {
  if (!exact(detail, ["kind", "reason", "old", "new", "openable"]) || detail.kind !== "closed" || detail.reason !== file.closed ||
      !validateContent(detail.old, file.oldPath === null, Number.MAX_SAFE_INTEGER, budget) ||
      !validateContent(detail.new, file.newPath === null, Number.MAX_SAFE_INTEGER, budget)) return false;
  const size = Math.max(detail.old?.size ?? 0, detail.new?.size ?? 0);
  return detail.openable === (size <= limits.openBytes) &&
    (file.closed === "lockfile" || (file.closed === "large") === (size > limits.largeBytes));
}

function validReason(reason: unknown, open: boolean): reason is Reason {
  return reason === "limit" || (open && oneOf(reason, reasons));
}

// A closed file is only described until it is opened, and no other file is opened.
function validateDetail(detail: unknown, file: FileChange, open: boolean, after: number, budget: Budget): detail is Detail {
  if (open && file.closed === null) return false;
  const { oldPath, newPath, oldMode, newMode, change } = file;
  const oldAbsent = oldPath === null;
  const newAbsent = newPath === null;
  if (exact(detail, ["kind", "reason"]) && detail.kind === "unavailable") {
    // Only opening a file reads the repository.
    return validReason(detail.reason, open);
  }
  // Only text has a later page.
  if (after !== 0 && (detail as { kind?: unknown } | null)?.kind !== "text") return false;
  if (file.closed !== null && !open) return validateClosed(detail, file, budget);
  const kind = family(oldMode ?? newMode);
  if (change === "type-changed" || change === "mode-changed") return exact(detail, ["kind"]) && detail.kind === "metadata";
  if (kind === "regular") {
    if (exact(detail, ["kind"]) && detail.kind === "metadata") return file.closed === null;
    if (exact(detail, ["kind", "old", "new"])) {
      return detail.kind === "binary" && validateContent(detail.old, oldAbsent, limits.openBytes, budget) &&
        validateContent(detail.new, newAbsent, limits.openBytes, budget);
    }
    return validateText(detail, after, budget, oldAbsent, newAbsent);
  }
  if (!exact(detail, ["kind", "old", "new"])) return false;
  if (kind === "120000") {
    return detail.kind === "symlink" &&
      (oldAbsent ? detail.old === null : budget.hex(detail.old, true)) &&
      (newAbsent ? detail.new === null : budget.hex(detail.new, true));
  }
  const oid = (id: unknown) => validateOid(id, budget);
  return detail.kind === "gitlink" && (oldAbsent ? detail.old === null : oid(detail.old)) && (newAbsent ? detail.new === null : oid(detail.new));
}

// One response of the file list. Rules that span pages are in createListAssembly.
export function validPage(value: unknown, expected: ComparisonId, generation: number, after: number): value is ListPage {
  const budget = new Budget();
  if (!exact(value, ["id", "text", "generation", "listed", "total", "after", "files"]) ||
      !validComparisonId(value.id) || value.id !== expected || !budget.text(value.text, 512) ||
      !integer(value.generation, 1, limits.generation) || value.generation !== generation ||
      typeof value.listed !== "boolean" || !integer(value.total, 0, limits.total) || value.after !== after ||
      !boundedArray(value.files, limits.files)) return false;
  const count = value.files.length;
  if (value.listed) {
    // Every page of a non-empty list has files, so reading always progresses.
    if (value.total > limits.files || after + count > value.total || (count === 0 && value.total > 0)) return false;
  } else if (count !== 0 || after !== 0 || value.total === 0) return false;
  for (const [index, file] of value.files.entries()) {
    if (!validateFile(file, budget) || file.id !== `f${after + index + 1}`) return false;
  }
  // Shape, counts, and text are bounded before serialization.
  // validReply also checks the entire RPC envelope.
  return encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}

// Joins validated pages into one list. The host and the viewer each keep their
// own instance. Any page that does not follow the previous ones is refused, and
// the list is exposed only when it is complete.
export function createListAssembly() {
  let head: Omit<ListPage, "after" | "files"> | undefined;
  const files: FileChange[] = [];
  const oldPaths = new Set<string>();
  const newPaths = new Set<string>();
  let pathBytes = 0;
  const complete = () => head !== undefined && (!head.listed || files.length === head.total);
  return {
    /** The position to request next, while a started list is incomplete. */
    next: (): number | undefined => head && !complete() ? files.length : undefined,
    add(page: ListPage): boolean {
      const { id, text, generation, listed, total } = page;
      if (complete() || page.after !== files.length ||
          (head && (head.id !== id || head.text !== text || head.generation !== generation ||
            head.listed !== listed || head.total !== total))) return false;
      head = { id, text, generation, listed, total };
      for (const file of page.files) {
        const { oldPath, newPath } = file;
        pathBytes += (oldPath?.length ?? 0) + (newPath?.length ?? 0);
        if (pathBytes > limits.pathBytes ||
            (oldPath !== null && oldPaths.has(oldPath)) || (newPath !== null && newPaths.has(newPath))) return false;
        if (oldPath !== null) oldPaths.add(oldPath);
        if (newPath !== null) newPaths.add(newPath);
        files.push(file);
      }
      return true;
    },
    comparison: (): Comparison | undefined => head && complete() ? { ...head, files } : undefined,
    progress: () => ({ received: files.length, total: head?.total ?? 0 }),
  };
}

// Checks a validated outline against the rows of its diff, as they arrive.
function createOutlineCheck({ functions, other }: Outline) {
  type Side = "old" | "new";
  const seen = functions.map(() => ({ deletions: 0, additions: 0 }));
  const seenOther = { deletions: 0, additions: 0 };
  // Where each function begins in the complete diff: the lines of both sides
  // before it. Every row has at least one, so later rows have a higher number.
  const places: (number | undefined)[] = functions.map(() => undefined);
  const sorted = (side: Side) => functions.map((_, index) => index).filter(index => functions[index][side])
    .sort((a, b) => functions[a][side]!.start - functions[b][side]!.start);
  const order = { old: sorted("old"), new: sorted("new") };
  // How many functions of each side begin at or before the current line, and
  // those of them that have not ended, with the innermost one last.
  const at = { old: 0, new: 0 };
  const open = { old: [] as number[], new: [] as number[] };
  // The changed rows that must still arrive.
  let left = functions.reduce((sum, value) => sum + value.deletions + value.additions, other.deletions + other.additions);
  // `line` is on `side`, and `before` lines of the other side come before it.
  const visit = (side: Side, line: number, before: number, changed: boolean) => {
    const stack = open[side];
    const endedBefore = (first: number) => stack.length > 0 && functions[stack[stack.length - 1]][side]!.end < first;
    while (at[side] < order[side].length && functions[order[side][at[side]]][side]!.start <= line) {
      const begun = order[side][at[side]++];
      while (endedBefore(functions[begun][side]!.start)) stack.pop();
      stack.push(begun);
    }
    while (endedBefore(line)) stack.pop();
    // A line counts for the innermost function around it.
    const index = stack[stack.length - 1];
    const inside = index !== undefined;
    if (inside && functions[index][side]!.start === line && side === (functions[index].change === "removed" ? "old" : "new")) places[index] = line - 1 + before;
    if (changed) {
      const counts = inside ? seen[index] : seenOther;
      counts[side === "old" ? "deletions" : "additions"]++;
      left--;
    }
  };
  return {
    /** The unchanged lines after these, up to and including line `end` of the old side. */
    skip(old: number, next: number, end: number) {
      for (const [index, value] of functions.entries()) {
        const removed = value.change === "removed";
        const before = (removed ? value.old! : value.new!).start - 1;
        const offset = before - (removed ? old : next);
        if (offset >= 0 && old + offset < end) places[index] = old + next + 2 * offset;
      }
    },
    row(row: Row, old: number, next: number) {
      if (row.old !== null) visit("old", row.old, next, row.new === null);
      if (row.new !== null) visit("new", row.new, old, row.old === null);
    },
    /** Whether everything received fits, up to these lines and with so many rows to come. */
    fits(old: number, next: number, rows: number): boolean {
      const equal = (a: Counts, b: Counts) => a.deletions === b.deletions && a.additions === b.additions;
      const within = (a: Counts, b: Counts) => a.deletions <= b.deletions && a.additions <= b.additions;
      if (left > rows || !(rows === 0 ? equal : within)(seenOther, other)) return false;
      let last = -1;
      let lastRemoved = false;
      let missing = false;
      return functions.every((value, index) => {
        const passed = rows === 0 || ((value.old?.end ?? 0) <= old && (value.new?.end ?? 0) <= next);
        if (!(passed ? equal : within)(seen[index], value)) return false;
        const place = places[index];
        if (place === undefined) return missing = true;
        // At the same line, a removed function comes first.
        if (missing || place < last || (place === last && !lastRemoved)) return false;
        last = place;
        lastRemoved = value.change === "removed";
        return true;
      });
    },
  };
}

// Unchanged lines that a diff leaves out, by their numbers on the new side. The
// number on the old side is `offset` more. The file ends after the `last` gap.
export type HiddenLines = { start: number; end: number; offset: number; last: boolean };

// Checks that validated pages of one diff follow each other. The host and the
// viewer each keep their own instance. It holds positions, never rows.
export function createDetailAssembly() {
  let total: number | undefined;
  let rest = 0;
  const gaps: HiddenLines[] = [];
  const hide = (count: number, last: boolean) => {
    if (count > 0) gaps.push({ start: next + 1, end: next + count, offset: old - next, last });
  };
  let received = 0;
  // The last line received of each side, and whether the file ends there.
  let old = 0;
  let next = 0;
  let oldFinished = false;
  let newFinished = false;
  // Whether the last hunk has a change so far. A page can end before it.
  let changed = true;
  let outline: ReturnType<typeof createOutlineCheck> | undefined;
  return {
    /** The position to request next, while a started diff is incomplete. */
    next: (): number | undefined => total !== undefined && received < total ? received : undefined,
    /** The gap that hides all of these lines, as far as the pages tell. */
    gap: (start: number, count: number): HiddenLines | undefined => gaps.find(gap => gap.start <= start && start + count - 1 <= gap.end),
    add(page: TextPage): boolean {
      if (received === total || page.after !== received || (total !== undefined && (page.total !== total || page.rest !== rest))) return false;
      total = page.total;
      rest = page.rest;
      if (page.outline) outline = createOutlineCheck(page.outline);
      for (const { oldStart, oldCount, newStart, newCount, continues, rows } of page.hunks) {
        const oldBefore = linesBefore(oldStart, oldCount);
        const newBefore = linesBefore(newStart, newCount);
        // Unchanged lines that no row shows. Separate hunks have at least one
        // between them, and the pieces of one hunk have none.
        const skipped = oldBefore - old;
        if (skipped < 0 || newBefore - next !== skipped || continues !== (received > 0 && skipped === 0) ||
            (oldFinished && skipped + oldCount > 0) || (newFinished && skipped + newCount > 0) ||
            (!continues && !changed)) return false;
        changed = (continues && changed) || rows.some(row => row.kind !== "context");
        oldFinished ||= rows.some(row => row.kind !== "addition" && row.ending === "none");
        newFinished ||= rows.some(row => row.kind !== "deletion" && row.ending === "none");
        outline?.skip(old, next, oldBefore);
        hide(skipped, false);
        old = oldBefore;
        next = newBefore;
        for (const row of rows) {
          outline?.row(row, old, next);
          old = row.old ?? old;
          next = row.new ?? next;
        }
        received += rows.length;
      }
      if (received > total || (received === total && !changed) || (rest > 0 && (oldFinished || newFinished)) ||
          Math.max(old, next) + rest > limits.line) return false;
      if (received === total) {
        outline?.skip(old, next, Infinity);
        hide(rest, true);
      }
      const fits = !outline || outline.fits(old, next, total - received);
      // No later page or range needs the check, and it holds the functions.
      if (received === total) outline = undefined;
      return fits;
    },
  };
}

// The rows loaded so far. The pieces of one hunk appear as one hunk, and each
// piece keeps its array, so that rows already shown need no new rendering.
export type JoinedHunk = Omit<Hunk, "continues" | "rows"> & { pieces: Row[][] };
export type JoinedText = { kind: "text"; total: number; received: number; outline: Outline | null; rest: number; hunks: JoinedHunk[] };

// A detail as the viewer keeps it, with the joined pages of a text diff, and the
// unchanged lines shown around them.
export type ShownDetail = Omit<DetailReply, "id" | "detail"> & { detail: JoinedText | Exclude<Detail, TextPage>; context?: ShownContext };

export function joinPage(earlier: JoinedText | undefined, page: TextPage): JoinedText {
  const hunks = earlier ? [...earlier.hunks] : [];
  let received = page.after;
  for (const { continues, rows, ...ranges } of page.hunks) {
    received += rows.length;
    const last = continues ? hunks.pop() : undefined;
    hunks.push(last ? {
      oldStart: last.oldCount > 0 ? last.oldStart : ranges.oldStart,
      oldCount: last.oldCount + ranges.oldCount,
      newStart: last.newCount > 0 ? last.newStart : ranges.newStart,
      newCount: last.newCount + ranges.newCount,
      pieces: [...last.pieces, rows],
    } : { ...ranges, pieces: [rows] });
  }
  return { kind: "text", total: page.total, received, outline: earlier ? earlier.outline : page.outline, rest: page.rest, hunks };
}

// Characters that are not shown as they are in a name, a path, a link target, the
// title or the name of a function, because they cannot be seen or look like an
// ordinary space. The tables are those of the browser.
const hidden = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\p{Co}\p{Cn}\u2800]|(?! )\p{Zs}/u;
const mark = /\p{M}/u;
// How many combining marks can follow one character.
const stacked = 4;

const writtenByte = (byte: number) => "\\x" + byte.toString(16).padStart(2, "0");
function writtenCharacter(char: string) {
  if (char === "\\") return "\\\\";
  return char === "\t" ? "\\t" : "\\u{" + char.codePointAt(0)!.toString(16) + "}";
}

// The smallest value for each length of a UTF-8 sequence. A smaller one is an
// overlong form.
const smallest = [0, 0, 0x80, 0x800, 0x10000];

// The characters of UTF-8 bytes, each as a string. A byte that is not part of
// valid UTF-8 is given as a number, and the bytes after it are read again.
export function characters(bytes: number[]): (string | number)[] {
  const found: (string | number)[] = [];
  for (let at = 0; at < bytes.length;) {
    const first = bytes[at];
    const length = first < 0x80 ? 1 : first < 0xc0 ? 0 : first < 0xe0 ? 2 : first < 0xf0 ? 3 : first < 0xf8 ? 4 : 0;
    let code = length === 1 ? first : first & (0x7f >> length);
    let valid = length > 0;
    for (let next = 1; valid && next < length; next++) {
      const byte = bytes[at + next];
      valid = (byte & 0xc0) === 0x80;
      code = code * 64 + (byte & 0x3f);
    }
    if (valid && code >= smallest[length] && !(code >= 0xd800 && code <= 0xdfff) && code <= 0x10ffff) {
      found.push(String.fromCodePoint(code));
      at += length;
    } else {
      found.push(first);
      at++;
    }
  }
  return found;
}

export function bytesOf(hex: string) {
  const bytes: number[] = [];
  for (let at = 0; at < hex.length; at += 2) bytes.push(Number.parseInt(hex.slice(at, at + 2), 16));
  return bytes;
}

// A path or link target as text. Valid UTF-8 is shown as written, and nothing is
// normalized. A literal backslash is doubled, so that nothing typed looks like
// what is written out. A combining mark is written out if it has no character of
// this part of the path to join: at its start, after a written-out one, and
// after four other marks. So it cannot join a `/` or cover other rows.
export function displayBytes(hex: string): string {
  let result = "";
  // How many marks can follow.
  let room = 0;
  for (const char of characters(bytesOf(hex))) {
    if (typeof char === "number") {
      result += writtenByte(char);
      room = 0;
    } else if (char === "/") {
      result += char;
      room = 0;
    } else if (char >= " " && char <= "~") {
      result += char === "\\" ? "\\\\" : char;
      room = stacked;
    } else if (hidden.test(char) || (mark.test(char) && room === 0)) {
      result += writtenCharacter(char);
      room = 0;
    } else {
      result += char;
      room = mark.test(char) ? room - 1 : stacked;
    }
  }
  return result;
}

// Line text in pieces: ordinary text at the even positions, and at each odd
// position one character that needs an element of its own. That is a tab, or a
// character that is written out because it must not reach the page.
export function linePieces(text: string): string[] {
  return text.split(/([\p{Cc}\p{Cf}\p{Zl}\p{Zp}])/u);
}

// The same as one string, for a place that shows only text. A tab stays a tab.
export function displayLine(text: string): string {
  return linePieces(text).map((piece, index) => index % 2 === 0 || piece === "\t" ? piece : writtenCharacter(piece)).join("");
}

// For the names of functions and the title, which are single values without
// elements. It writes out the same characters as a path, one by one.
export function displayText(text: string): string {
  return Array.from(text, char => char === "\\" || hidden.test(char) ? writtenCharacter(char) : char).join("");
}

function validFileId(value: unknown): value is string {
  return typeof value === "string" && /^f[1-9][0-9]{0,3}(?![\s\S])/.test(value) && Number(value.slice(1)) <= limits.files;
}

export function validRequest(value: unknown): value is Request {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return false;
  const request = value as Record<string, unknown>;
  if (request.v !== 11 || !integer(request.id, 1, Number.MAX_SAFE_INTEGER)) return false;
  if (request.op === "session:read") return exact(request, ["v", "id", "op", "resource"]) && request.resource === null;
  const keys = ["v", "id", "op", "resource", "generation"];
  if (request.op === "diff:detail") keys.push("fileId", "open", "after");
  else if (request.op === "diff:manifest") keys.push("after");
  else if (request.op === "context:read") keys.push("fileId", "open", "start", "count", "edge");
  else if (request.op !== "diff:refresh") return false;
  // A refresh needs a generation after the current one.
  const last = request.op === "diff:refresh" ? limits.generation - 1 : limits.generation;
  return exact(request, keys) && validComparisonId(request.resource) && integer(request.generation, 1, last) &&
    (request.op !== "diff:manifest" || integer(request.after, 0, limits.files - 1)) &&
    (request.op !== "diff:detail" || (validFileId(request.fileId) && typeof request.open === "boolean" && integer(request.after, 0, limits.detailRows - 1))) &&
    (request.op !== "context:read" || (validFileId(request.fileId) && typeof request.open === "boolean" &&
      integer(request.start, 1, limits.line) && integer(request.count, 1, limits.contextLines) && oneOf(request.edge, ["start", "end"])));
}

export function validDetail(value: unknown, expected: ComparisonId, generation: number, file: FileChange, open: boolean, after: number): value is DetailReply {
  return exact(value, ["id", "generation", "fileId", "detail"]) && value.id === expected && value.generation === generation &&
    value.fileId === file.id && validateDetail(value.detail, file, open, after, new Budget()) &&
    encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}

// Only a success has another generation, and it is exactly the next one.
export function validRefresh(value: unknown, expected: ComparisonId, generation: number): value is RefreshReply {
  return exact(value, ["id", "generation", "outcome"]) && value.id === expected &&
    (value.outcome === "refreshed" ? value.generation === generation + 1 :
      oneOf(value.outcome, refreshFailures) && value.generation === generation);
}

// The lines must be the complete range of the request, or fewer from its edge,
// with the numbers of both sides that the gap gives them.
function validContext(value: unknown, request: ContextRequest, gap: HiddenLines): value is ContextReply {
  const { start, count, edge, open } = request;
  if (start < gap.start || start + count - 1 > gap.end) return false;
  if (!exact(value, ["id", "generation", "fileId", "start", "context"]) || value.id !== request.resource ||
      value.generation !== request.generation || value.fileId !== request.fileId || value.start !== start) return false;
  const { context } = value;
  if (exact(context, ["kind", "seconds"])) return context.kind === "wait" && integer(context.seconds, 1, limits.contextWait);
  if (exact(context, ["kind", "reason"])) return context.kind === "unavailable" && validReason(context.reason, open);
  if (!exact(context, ["kind", "rows"]) || context.kind !== "lines" || !boundedArray(context.rows, count) || context.rows.length === 0) return false;
  const first = edge === "start" ? start : start + count - context.rows.length;
  const budget = new Budget();
  return context.rows.every((row, index) => {
    const line = first + index;
    return validateRow(row, budget) && row.kind === "context" && row.new === line && row.old === line + gap.offset &&
      (row.ending !== "none" || (gap.last && line === gap.end));
  });
}

/** `file` is for a detail, and `gap` for unchanged lines. */
export function validReply(value: unknown, request: Request, file?: FileChange, gap?: HiddenLines): value is {v: 11, id: number, result: unknown} {
  if (!exact(value, ["v", "id", "result"]) || value.v !== 11 || value.id !== request.id) return false;
  const valid = request.op === "session:read" ? validSession(value.result) :
    request.op === "diff:manifest" ? validPage(value.result, request.resource, request.generation, request.after) :
    request.op === "diff:refresh" ? validRefresh(value.result, request.resource, request.generation) :
    request.op === "context:read" ? gap !== undefined && validContext(value.result, request, gap) :
    file !== undefined && file.id === request.fileId && validDetail(value.result, request.resource, request.generation, file, request.open, request.after);
  return valid && encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}
