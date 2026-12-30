// US-073, US-074: where the comments of a review are kept. The host asks one
// question at the start: can this session continue after a reload? Only this file
// knows what follows from it (ADR 0043).
import { byteLength, exact, limits, validComparisonId, validPlace, type Place } from "./contract";

export type Comment = Place & { text: string };
/** `draft` is the comment that is being written. `index` is that of the comment
 * that it changes. */
export type Draft = Comment & { index?: number };
/** `began` is true from the start of a request that sends the feedback until its
 * answer says that nothing was sent. */
export type Kept = { comments: Comment[]; general: string; draft?: Draft; began: boolean };

export type CommentStore = {
  read(): Kept;
  write(kept: Kept): void;
  delete(): void;
  /** Whether a reload loses what was written last, so that the page has to warn. */
  readonly lostOnReload: boolean;
};

const name = "between-review";
const placeKeys = ["fileId", "side", "first", "last", "text"];

function placed(value: unknown, more: string[] = []): value is Record<string, unknown> & Comment {
  return exact(value, [...placeKeys, ...more]) && validPlace(value) && typeof value.text === "string";
}
const copy = ({ fileId, side, first, last, text }: Comment): Comment => ({ fileId, side, first, last, text });

// What is stored is checked like any other input. A text that is still being
// written can be too long to be sent, as in the page itself, but not without end.
function parse(stored: string): { comparison: string; kept: Kept } | undefined {
  if (stored.length > 4 * limits.reviewBytes) return undefined;
  const value: unknown = JSON.parse(stored);
  if (!exact(value, ["v", "comparison", "comments", "general", "draft", "began"]) || value.v !== 1 || !validComparisonId(value.comparison)) return undefined;
  const { comparison, comments, general, draft, began } = value;
  if (!Array.isArray(comments) || comments.length > limits.comments || typeof general !== "string" || typeof began !== "boolean") return undefined;
  if (!comments.every(comment => placed(comment) && comment.text.trim() !== "" && byteLength(comment.text) <= limits.commentBytes)) return undefined;
  if (byteLength(JSON.stringify(comments)) > limits.reviewBytes || byteLength(general) > limits.reviewBytes) return undefined;
  const kept: Kept = { comments: comments.map(copy), general, began };
  if (draft === null) return { comparison, kept };
  if (!placed(draft, ["index"]) || byteLength(draft.text) > limits.reviewBytes) return undefined;
  const index: unknown = draft.index;
  if (index === null) return comments.length < limits.comments ? { comparison, kept: { ...kept, draft: copy(draft) } } : undefined;
  if (typeof index !== "number" || !Object.hasOwn(kept.comments, index)) return undefined;
  return { comparison, kept: { ...kept, draft: { ...copy(draft), index } } };
}

function remove() {
  try {
    sessionStorage.removeItem(name);
  } catch {
    // Without a storage there is no entry either.
  }
}

// A wrong entry, or one of another comparison, is deleted.
function load(comparison?: string): Kept | undefined {
  try {
    const stored = sessionStorage.getItem(name);
    if (stored === null) return undefined;
    const found = parse(stored);
    if (found && (comparison === undefined || found.comparison === comparison)) return found.kept;
  } catch {
    // Blocked, or not even JSON.
  }
  remove();
  return undefined;
}

// Returns whether a reload brings this back. An earlier state is never left there,
// because it could say that nothing was sent.
function save(comparison: string | undefined, { comments, general, draft, began }: Kept): boolean {
  if (comments.length === 0 && general === "" && !draft && !began) {
    remove();
    return true;
  }
  try {
    const text = JSON.stringify({ v: 1, comparison, comments, general, draft: draft ? { ...draft, index: draft.index ?? null } : null, began });
    if (!parse(text)) throw new Error("not storable");
    sessionStorage.setItem(name, text);
    return true;
  } catch {
    remove();
    return false;
  }
}

/** The one place that chooses. A session that continues after a reload gets the
 * session storage of the tab, and every other one the memory of the page. Without
 * `comparison`, this reads what any earlier page of this tab and address left. */
export function commentStore(continues: boolean, comparison?: string): CommentStore {
  const nothing = (): Kept => ({ comments: [], general: "", began: false });
  let kept = (continues ? load(comparison) : undefined) ?? nothing();
  let lost = !continues;
  return {
    read: () => kept,
    write(value) {
      kept = value;
      if (continues) lost = !save(comparison, value);
    },
    delete() {
      kept = nothing();
      if (continues) remove();
    },
    get lostOnReload() { return lost; },
  };
}
