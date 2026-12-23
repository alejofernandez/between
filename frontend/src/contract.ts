// US-017 synthetic protocol v2. Keep independent of UI and transport.
export type ComparisonId = "demo-a" | "demo-b";
export type Mode = "100644" | "100755" | "120000" | "160000";
export type Change = "added" | "deleted" | "modified" | "renamed" | "mode-changed" | "type-changed";
export type Row = { kind: "context" | "addition" | "deletion"; old: number | null; new: number | null; text: string; ending: "lf" | "crlf" | "none" };
export type Hunk = { oldStart: number; oldCount: number; newStart: number; newCount: number; rows: Row[] };
export type Detail = { kind: "text"; hunks: Hunk[] } | { kind: "binary" | "metadata" | "unavailable" } | { kind: "symlink" | "gitlink"; old: string | null; new: string | null };
export type FileChange = { id: string; change: Change; oldPath: string | null; newPath: string | null; oldMode: Mode | null; newMode: Mode | null };
export type Comparison = { id: ComparisonId; text: string; generation: number; files: FileChange[] };
export type Session = { comparison: ComparisonId; generation: number; scopes: ("session:read" | "diff:read")[] };
export type DetailReply = { id: ComparisonId; generation: number; fileId: string; detail: Detail };
export type Request = { v: 2; id: number; op: "session:read"; resource: null } |
  { v: 2; id: number; op: "diff:manifest"; resource: ComparisonId; generation: number } |
  { v: 2; id: number; op: "diff:detail"; resource: ComparisonId; generation: number; fileId: string };

export const limits = { files: 64, hunks: 128, rows: 2048, textBytes: 256 * 1024, responseBytes: 256 * 1024, line: 32768, field: 4096, generation: 2147483647 } as const;
const encoder = new TextEncoder();
const modes = ["100644", "100755", "120000", "160000"];
const changes = ["added", "deleted", "modified", "renamed", "mode-changed", "type-changed"];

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
  hex(value: unknown, allowEmpty = false): value is string {
    return this.text(value) && (allowEmpty || value.length > 0) && value.length % 2 === 0 && !/[^0-9a-f]/.test(value);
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
  if (!exact(value, ["id", "change", "oldPath", "newPath", "oldMode", "newMode"]) ||
      !budget.text(value.id, 32) || !validFileId(value.id) || !oneOf(value.change, changes)) return false;
  const { oldPath, newPath, oldMode, newMode, change } = value;
  const oldAbsent = oldPath === null;
  const newAbsent = newPath === null;
  if ((oldAbsent ? oldMode !== null : !budget.hex(oldPath) || !oneOf(oldMode, modes)) ||
      (newAbsent ? newMode !== null : !budget.hex(newPath) || !oneOf(newMode, modes)) ||
      (oldAbsent && newAbsent)) return false;
  if (oldAbsent !== (change === "added") || newAbsent !== (change === "deleted")) return false;
  if (!oldAbsent && !newAbsent) {
    if ((change === "renamed") !== (oldPath !== newPath) ||
        (change === "type-changed") !== (family(oldMode) !== family(newMode)) ||
        (change === "mode-changed" && oldMode === newMode)) return false;
  }
  return true;
}

function validateDetail(detail: unknown, file: FileChange, budget: Budget): detail is Detail {
  const { oldPath, newPath, oldMode, newMode, change } = file;
  const oldAbsent = oldPath === null;
  const newAbsent = newPath === null;
  if (exact(detail, ["kind"]) && detail.kind === "unavailable") return true;
  const kind = family(oldMode ?? newMode);
  if (change === "type-changed" || change === "mode-changed") return exact(detail, ["kind"]) && detail.kind === "metadata";
  if (kind === "regular") {
    if (exact(detail, ["kind"]) && (detail.kind === "binary" || detail.kind === "metadata")) return true;
    return exact(detail, ["kind", "hunks"]) && detail.kind === "text" && validateHunks(detail.hunks, budget, oldAbsent, newAbsent);
  }
  if (!exact(detail, ["kind", "old", "new"])) return false;
  if (kind === "120000") {
    return detail.kind === "symlink" &&
      (oldAbsent ? detail.old === null : budget.hex(detail.old, true)) &&
      (newAbsent ? detail.new === null : budget.hex(detail.new, true));
  }
  const oid = (id: unknown) => budget.text(id, 40) && /^[0-9a-f]{40}$/.test(id);
  return detail.kind === "gitlink" && (oldAbsent ? detail.old === null : oid(detail.old)) && (newAbsent ? detail.new === null : oid(detail.new));
}

export function validComparison(value: unknown, expected: ComparisonId, generation: number): value is Comparison {
  const budget = new Budget();
  if (!exact(value, ["id", "text", "generation", "files"]) ||
      !validComparisonId(value.id) || value.id !== expected || !budget.text(value.text, 512) ||
      !integer(value.generation, 1, limits.generation) || value.generation !== generation || !boundedArray(value.files, limits.files)) return false;
  const oldPaths = new Set<string>();
  const newPaths = new Set<string>();
  for (const [index, file] of value.files.entries()) {
    if (!validateFile(file, budget) || file.id !== `f${index + 1}` ||
        (file.oldPath !== null && oldPaths.has(file.oldPath)) || (file.newPath !== null && newPaths.has(file.newPath))) return false;
    if (file.oldPath !== null) oldPaths.add(file.oldPath);
    if (file.newPath !== null) newPaths.add(file.newPath);
  }
  // Shape, counts, and text are bounded before serialization.
  // validReply also checks the entire RPC envelope.
  return encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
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
  return typeof value === "string" && /^f[1-9][0-9]?(?![\s\S])/.test(value) && Number(value.slice(1)) <= limits.files;
}

export function validRequest(value: unknown): value is Request {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return false;
  const request = value as Record<string, unknown>;
  if (request.v !== 2 || !integer(request.id, 1, Number.MAX_SAFE_INTEGER)) return false;
  if (request.op === "session:read") return exact(request, ["v", "id", "op", "resource"]) && request.resource === null;
  const keys = ["v", "id", "op", "resource", "generation"];
  if (request.op === "diff:detail") keys.push("fileId");
  else if (request.op !== "diff:manifest") return false;
  return exact(request, keys) && validComparisonId(request.resource) && integer(request.generation, 1, limits.generation) &&
    (request.op !== "diff:detail" || validFileId(request.fileId));
}

export function validDetail(value: unknown, expected: ComparisonId, generation: number, file: FileChange): value is DetailReply {
  return exact(value, ["id", "generation", "fileId", "detail"]) && value.id === expected && value.generation === generation &&
    value.fileId === file.id && validateDetail(value.detail, file, new Budget()) &&
    encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}

export function validReply(value: unknown, request: Request, file?: FileChange): value is {v: 2, id: number, result: unknown} {
  if (!exact(value, ["v", "id", "result"]) || value.v !== 2 || value.id !== request.id) return false;
  const valid = request.op === "session:read" ? validSession(value.result) :
    request.op === "diff:manifest" ? validComparison(value.result, request.resource, request.generation) :
    file !== undefined && file.id === request.fileId && validDetail(value.result, request.resource, request.generation, file);
  return valid && encoder.encode(JSON.stringify(value)).length <= limits.responseBytes;
}
