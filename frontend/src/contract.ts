// US-036 protocol v7. Keep independent of UI and transport.
// A demo name, or 32 lowercase hexadecimal digits for a repository.
export type ComparisonId = string;
export type Mode = "100644" | "100755" | "120000" | "160000";
export type Change = "added" | "deleted" | "modified" | "renamed" | "mode-changed" | "type-changed";
// The bytes of a long line that are not shown on each side of its text.
export type Cut = { before: number; after: number };
export type Row = { kind: "context" | "addition" | "deletion"; old: number | null; new: number | null; text: string; ending: "lf" | "crlf" | "none"; cut: Cut | null };
export type Hunk = { oldStart: number; oldCount: number; newStart: number; newCount: number; continues: boolean; rows: Row[] };
// One page of a text diff. Each hunk describes only its rows on this page.
export type TextPage = { kind: "text"; total: number; after: number; hunks: Hunk[] };
export type ClosedReason = "lockfile" | "large" | "deferred";
// The recorded size and object ID of one side.
export type Content = { size: number; oid: string };
export type Detail = TextPage | { kind: "metadata" } |
  { kind: "binary"; old: Content | null; new: Content | null } |
  { kind: "closed"; reason: ClosedReason; old: Content | null; new: Content | null; openable: boolean } |
  { kind: "unavailable"; reason: "limit" | "changed" | "unreadable" } |
  { kind: "symlink" | "gitlink"; old: string | null; new: string | null };
export type FileChange = { id: string; change: Change; oldPath: string | null; newPath: string | null; oldMode: Mode | null; newMode: Mode | null; closed: ClosedReason | null };
export type Comparison = { id: ComparisonId; text: string; generation: number; listed: boolean; total: number; files: FileChange[] };
export type ListPage = Comparison & { after: number };
export type Progress = { received: number; total: number };
export type Session = { comparison: ComparisonId; generation: number; scopes: ("session:read" | "diff:read" | "diff:refresh")[] };
export type RefreshFailure = "changed" | "limit" | "unsupported" | "unreadable";
export type RefreshOutcome = "refreshed" | RefreshFailure;
export type RefreshReply = { id: ComparisonId; generation: number; outcome: RefreshOutcome };
export type DetailReply = { id: ComparisonId; generation: number; fileId: string; detail: Detail };
export type Request = { v: 7; id: number; op: "session:read"; resource: null } |
  { v: 7; id: number; op: "diff:manifest"; resource: ComparisonId; generation: number; after: number } |
  { v: 7; id: number; op: "diff:detail"; resource: ComparisonId; generation: number; fileId: string; open: boolean; after: number } |
  { v: 7; id: number; op: "diff:refresh"; resource: ComparisonId; generation: number };

export const limits = { files: 2000, total: 65536, pathBytes: 2 * 1024 * 1024, hunks: 128, rows: 2048, detailRows: 262144, textBytes: 256 * 1024, responseBytes: 256 * 1024, line: 131072, field: 4096, cutText: 512, largeBytes: 512 * 1024, openBytes: 4 * 1024 * 1024, path: 8192, generation: 2147483647 } as const;
const encoder = new TextEncoder();
const modes = ["100644", "100755", "120000", "160000"];
const changes = ["added", "deleted", "modified", "renamed", "mode-changed", "type-changed"];
const closedReasons = ["lockfile", "large", "deferred"];
const scopes = ["session:read", "diff:read", "diff:refresh"];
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
  return exact(value, ["comparison", "scopes", "generation"]) && validComparisonId(value.comparison) &&
    integer(value.generation, 1, limits.generation) &&
    boundedArray(value.scopes, scopes.length) &&
    new Set(value.scopes).size === value.scopes.length &&
    value.scopes.every(scope => oneOf(scope, scopes));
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

// One page of a text diff, and each hunk alone. Rules that span hunks and pages
// are in createDetailAssembly.
function validateText(detail: unknown, after: number, budget: Budget, oldAbsent: boolean, newAbsent: boolean): detail is TextPage {
  if (!exact(detail, ["kind", "total", "after", "hunks"]) || detail.kind !== "text" ||
      !integer(detail.total, 0, limits.detailRows) || detail.after !== after || !boundedArray(detail.hunks, limits.hunks)) return false;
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
    if (!exact(row, ["kind", "old", "new", "text", "ending", "cut"]) ||
        !oneOf(row.kind, ["context", "addition", "deletion"]) ||
        !oneOf(row.ending, ["lf", "crlf", "none"]) ||
        !budget.text(row.text) || /[\n\0]/.test(row.text) || !validateCut(row.cut, row.kind, row.text)) return false;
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

// A closed file is only described until it is opened, and no other file is opened.
function validateDetail(detail: unknown, file: FileChange, open: boolean, after: number, budget: Budget): detail is Detail {
  if (open && file.closed === null) return false;
  const { oldPath, newPath, oldMode, newMode, change } = file;
  const oldAbsent = oldPath === null;
  const newAbsent = newPath === null;
  if (exact(detail, ["kind", "reason"]) && detail.kind === "unavailable") {
    // Only opening a file reads the repository.
    return detail.reason === "limit" || (open && oneOf(detail.reason, ["changed", "unreadable"]));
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

// Checks that validated pages of one diff follow each other. The host and the
// viewer each keep their own instance. It holds positions, never rows.
export function createDetailAssembly() {
  let total: number | undefined;
  let received = 0;
  // The last line received of each side, and whether the file ends there.
  let old = 0;
  let next = 0;
  let oldFinished = false;
  let newFinished = false;
  // Whether the last hunk has a change so far. A page can end before it.
  let changed = true;
  return {
    /** The position to request next, while a started diff is incomplete. */
    next: (): number | undefined => total !== undefined && received < total ? received : undefined,
    add(page: TextPage): boolean {
      if (received === total || page.after !== received || (total !== undefined && page.total !== total)) return false;
      total = page.total;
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
        old = oldBefore + oldCount;
        next = newBefore + newCount;
        received += rows.length;
      }
      return received < total || (received === total && changed);
    },
  };
}

// The rows loaded so far. The pieces of one hunk appear as one hunk, and each
// piece keeps its array, so that rows already shown need no new rendering.
export type JoinedHunk = Omit<Hunk, "continues" | "rows"> & { pieces: Row[][] };
export type JoinedText = { kind: "text"; total: number; received: number; hunks: JoinedHunk[] };

// A detail as the viewer keeps it, with the joined pages of a text diff.
export type ShownDetail = Omit<DetailReply, "id" | "detail"> & { detail: JoinedText | Exclude<Detail, TextPage> };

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
  return { kind: "text", total: page.total, received, hunks };
}

// Raw path/link bytes are printable ASCII or explicit escaped bytes. Literal
// backslashes are doubled, so the byte representation is unambiguous.
export function displayBytes(hex: string): string {
  let result = "";
  for (let i = 0; i < hex.length; i += 2) {
    const byte = Number.parseInt(hex.slice(i, i + 2), 16);
    result += byte === 92 ? "\\\\" : byte >= 32 && byte < 127 ? String.fromCharCode(byte) : "\\x" + hex.slice(i, i + 2);
  }
  return result;
}

// Preserve Unicode text while making controls, formatting marks (including
// bidi overrides), tabs and literal backslashes visible.
export function displayText(text: string): string {
  return text.replace(/[\\\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, char => char === "\\" ? "\\\\" : char === "\t" ? "\\t" : "\\u{" + char.codePointAt(0)!.toString(16) + "}");
}

function validFileId(value: unknown): value is string {
  return typeof value === "string" && /^f[1-9][0-9]{0,3}(?![\s\S])/.test(value) && Number(value.slice(1)) <= limits.files;
}

export function validRequest(value: unknown): value is Request {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return false;
  const request = value as Record<string, unknown>;
  if (request.v !== 7 || !integer(request.id, 1, Number.MAX_SAFE_INTEGER)) return false;
  if (request.op === "session:read") return exact(request, ["v", "id", "op", "resource"]) && request.resource === null;
  const keys = ["v", "id", "op", "resource", "generation"];
  if (request.op === "diff:detail") keys.push("fileId", "open", "after");
  else if (request.op === "diff:manifest") keys.push("after");
  else if (request.op !== "diff:refresh") return false;
  // A refresh needs a generation after the current one.
  const last = request.op === "diff:refresh" ? limits.generation - 1 : limits.generation;
  return exact(request, keys) && validComparisonId(request.resource) && integer(request.generation, 1, last) &&
    (request.op !== "diff:manifest" || integer(request.after, 0, limits.files - 1)) &&
    (request.op !== "diff:detail" || (validFileId(request.fileId) && typeof request.open === "boolean" && integer(request.after, 0, limits.detailRows - 1)));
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

export function validReply(value: unknown, request: Request, file?: FileChange): value is {v: 7, id: number, result: unknown} {
  if (!exact(value, ["v", "id", "result"]) || value.v !== 7 || value.id !== request.id) return false;
  const valid = request.op === "session:read" ? validSession(value.result) :
    request.op === "diff:manifest" ? validPage(value.result, request.resource, request.generation, request.after) :
    request.op === "diff:refresh" ? validRefresh(value.result, request.resource, request.generation) :
    file !== undefined && file.id === request.fileId && validDetail(value.result, request.resource, request.generation, file, request.open, request.after);
  return valid && encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}
