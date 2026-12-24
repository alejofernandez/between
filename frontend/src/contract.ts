// US-024 protocol v4. Keep independent of UI and transport.
export type ComparisonId = "demo-a" | "demo-b";
export type Mode = "100644" | "100755" | "120000" | "160000";
export type Change = "added" | "deleted" | "modified" | "renamed" | "mode-changed" | "type-changed";
export type Row = { kind: "context" | "addition" | "deletion"; old: number | null; new: number | null; text: string; ending: "lf" | "crlf" | "none" };
export type Hunk = { oldStart: number; oldCount: number; newStart: number; newCount: number; rows: Row[] };
export type ClosedReason = "lockfile" | "large" | "deferred";
// The recorded size and object ID of one side.
export type Content = { size: number; oid: string };
export type Detail = { kind: "text"; hunks: Hunk[] } | { kind: "metadata" } |
  { kind: "binary"; old: Content | null; new: Content | null } |
  { kind: "closed"; reason: ClosedReason; old: Content | null; new: Content | null; openable: boolean } |
  { kind: "unavailable"; reason: "limit" | "changed" | "unreadable" } |
  { kind: "symlink" | "gitlink"; old: string | null; new: string | null };
export type FileChange = { id: string; change: Change; oldPath: string | null; newPath: string | null; oldMode: Mode | null; newMode: Mode | null; closed: ClosedReason | null };
export type Comparison = { id: ComparisonId; text: string; generation: number; listed: boolean; total: number; files: FileChange[] };
export type ListPage = Comparison & { after: number };
export type Progress = { received: number; total: number };
export type Session = { comparison: ComparisonId; generation: number; scopes: ("session:read" | "diff:read")[] };
export type DetailReply = { id: ComparisonId; generation: number; fileId: string; detail: Detail };
export type Request = { v: 4; id: number; op: "session:read"; resource: null } |
  { v: 4; id: number; op: "diff:manifest"; resource: ComparisonId; generation: number; after: number } |
  { v: 4; id: number; op: "diff:detail"; resource: ComparisonId; generation: number; fileId: string; open: boolean };

export const limits = { files: 2000, total: 65536, pathBytes: 2 * 1024 * 1024, hunks: 128, rows: 2048, textBytes: 256 * 1024, responseBytes: 256 * 1024, line: 32768, field: 4096, largeBytes: 512 * 1024, openBytes: 4 * 1024 * 1024, path: 8192, generation: 2147483647 } as const;
const encoder = new TextEncoder();
const modes = ["100644", "100755", "120000", "160000"];
const changes = ["added", "deleted", "modified", "renamed", "mode-changed", "type-changed"];
const closedReasons = ["lockfile", "large", "deferred"];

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
function family(mode: unknown) {
  return mode === "100644" || mode === "100755" ? "regular" : mode;
}
export function validComparisonId(value: unknown): value is ComparisonId {
  return value === "demo-a" || value === "demo-b";
}
function boundedArray(value: unknown, maximum: number): value is unknown[] {
  if (!Array.isArray(value) || value.length > maximum || Object.keys(value).length !== value.length) return false;
  for (let i = 0; i < value.length; i++) if (!Object.hasOwn(value, i)) return false;
  return true;
}
export function validSession(value: unknown): value is Session {
  return exact(value, ["comparison", "scopes", "generation"]) && validComparisonId(value.comparison) &&
    integer(value.generation, 1, limits.generation) &&
    boundedArray(value.scopes, 2) &&
    new Set(value.scopes).size === value.scopes.length &&
    value.scopes.every(scope => scope === "session:read" || scope === "diff:read");
}

class Budget {
  hunks = 0;
  rows = 0;
  textBytes = 0;

  text(value: unknown, max: number = limits.field): value is string {
    if (typeof value !== "string" || value.length > max || /[\uD800-\uDFFF]/u.test(value)) return false;
    const bytes = encoder.encode(value).length;
    this.textBytes += bytes;
    return bytes <= max && this.textBytes <= limits.textBytes;
  }
  hex(value: unknown, allowEmpty = false, max: number = limits.field): value is string {
    return this.text(value, max) && (allowEmpty || value.length > 0) && value.length % 2 === 0 && !/[^0-9a-f]/.test(value);
  }
}

function validateHunks(value: unknown, budget: Budget, oldAbsent: boolean, newAbsent: boolean): boolean {
  if (!boundedArray(value, limits.hunks - budget.hunks)) return false;
  if (value.length === 0) return oldAbsent || newAbsent;
  budget.hunks += value.length;
  let previousOldEnd = 0;
  let previousNewEnd = 0;
  let oldFinished = false;
  let newFinished = false;
  for (const hunk of value) {
    if (!exact(hunk, ["oldStart", "oldCount", "newStart", "newCount", "rows"]) ||
        !integer(hunk.oldStart, 0, limits.line) || !integer(hunk.newStart, 0, limits.line) ||
        !integer(hunk.oldCount, 0, limits.rows) || !integer(hunk.newCount, 0, limits.rows) ||
        !boundedArray(hunk.rows, limits.rows - budget.rows) || hunk.rows.length === 0) return false;
    if ((hunk.oldCount > 0 && hunk.oldStart === 0) || (hunk.newCount > 0 && hunk.newStart === 0) ||
        (oldAbsent && (hunk.oldCount !== 0 || hunk.oldStart !== 0)) ||
        (newAbsent && (hunk.newCount !== 0 || hunk.newStart !== 0))) return false;
    const oldBefore = hunk.oldStart - (hunk.oldCount > 0 ? 1 : 0);
    const newBefore = hunk.newStart - (hunk.newCount > 0 ? 1 : 0);
    if (oldBefore < previousOldEnd || newBefore < previousNewEnd ||
        oldBefore - previousOldEnd !== newBefore - previousNewEnd ||
        oldBefore + hunk.oldCount > limits.line || newBefore + hunk.newCount > limits.line ||
        (oldFinished && (oldBefore !== previousOldEnd || hunk.oldCount > 0)) ||
        (newFinished && (newBefore !== previousNewEnd || hunk.newCount > 0))) return false;
    let old = oldBefore;
    let next = newBefore;
    let changed = false;
    budget.rows += hunk.rows.length;
    for (const row of hunk.rows) {
      if (!exact(row, ["kind", "old", "new", "text", "ending"]) ||
          !oneOf(row.kind, ["context", "addition", "deletion"]) ||
          !oneOf(row.ending, ["lf", "crlf", "none"]) ||
          !budget.text(row.text) || /[\n\0]/.test(row.text)) return false;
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
      changed ||= row.kind !== "context";
    }
    if (!changed || old - oldBefore !== hunk.oldCount || next - newBefore !== hunk.newCount) return false;
    previousOldEnd = old;
    previousNewEnd = next;
  }
  return true;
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
function validateDetail(detail: unknown, file: FileChange, open: boolean, budget: Budget): detail is Detail {
  if (open && file.closed === null) return false;
  const { oldPath, newPath, oldMode, newMode, change } = file;
  const oldAbsent = oldPath === null;
  const newAbsent = newPath === null;
  if (exact(detail, ["kind", "reason"]) && detail.kind === "unavailable") {
    // Only opening a file reads the repository.
    return detail.reason === "limit" || (open && oneOf(detail.reason, ["changed", "unreadable"]));
  }
  if (file.closed !== null && !open) return validateClosed(detail, file, budget);
  const kind = family(oldMode ?? newMode);
  if (change === "type-changed" || change === "mode-changed") return exact(detail, ["kind"]) && detail.kind === "metadata";
  if (kind === "regular") {
    if (exact(detail, ["kind"]) && detail.kind === "metadata") return file.closed === null;
    if (exact(detail, ["kind", "old", "new"])) {
      return detail.kind === "binary" && validateContent(detail.old, oldAbsent, limits.openBytes, budget) &&
        validateContent(detail.new, newAbsent, limits.openBytes, budget);
    }
    return exact(detail, ["kind", "hunks"]) && detail.kind === "text" && validateHunks(detail.hunks, budget, oldAbsent, newAbsent);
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
  if (request.v !== 4 || !integer(request.id, 1, Number.MAX_SAFE_INTEGER)) return false;
  if (request.op === "session:read") return exact(request, ["v", "id", "op", "resource"]) && request.resource === null;
  const keys = ["v", "id", "op", "resource", "generation"];
  if (request.op === "diff:detail") keys.push("fileId", "open");
  else if (request.op === "diff:manifest") keys.push("after");
  else return false;
  return exact(request, keys) && validComparisonId(request.resource) && integer(request.generation, 1, limits.generation) &&
    (request.op !== "diff:manifest" || integer(request.after, 0, limits.files - 1)) &&
    (request.op !== "diff:detail" || (validFileId(request.fileId) && typeof request.open === "boolean"));
}

export function validDetail(value: unknown, expected: ComparisonId, generation: number, file: FileChange, open: boolean): value is DetailReply {
  return exact(value, ["id", "generation", "fileId", "detail"]) && value.id === expected && value.generation === generation &&
    value.fileId === file.id && validateDetail(value.detail, file, open, new Budget()) &&
    encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}

export function validReply(value: unknown, request: Request, file?: FileChange): value is {v: 4, id: number, result: unknown} {
  if (!exact(value, ["v", "id", "result"]) || value.v !== 4 || value.id !== request.id) return false;
  const valid = request.op === "session:read" ? validSession(value.result) :
    request.op === "diff:manifest" ? validPage(value.result, request.resource, request.generation, request.after) :
    file !== undefined && file.id === request.fileId && validDetail(value.result, request.resource, request.generation, file, request.open);
  return valid && encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}
