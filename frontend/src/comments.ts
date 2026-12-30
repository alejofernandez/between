// US-073: where the comments of a review are kept. The host asks one question at
// the start: can this session continue after a reload? Nothing else knows it.
import type { Place } from "./contract";

export type Comment = Place & { text: string };
/** `draft` is the comment that is being written. `index` is that of the comment
 * that it changes. */
export type Draft = Comment & { index?: number };
export type Kept = { comments: Comment[]; general: string; draft?: Draft };

export type CommentStore = {
  read(): Kept;
  write(kept: Kept): void;
  delete(): void;
  /** Whether a reload loses what is kept, so that the page has to warn. */
  lostOnReload: boolean;
};

function inMemory(): CommentStore {
  const nothing = (): Kept => ({ comments: [], general: "" });
  let kept = nothing();
  return { read: () => kept, write: value => { kept = value; }, delete: () => { kept = nothing(); }, lostOnReload: true };
}

/** The one place that chooses. A session that continues after a reload gets the
 * session storage of the tab here (US-074). Until then there is none in a review. */
export function commentStore(continues: boolean): CommentStore {
  if (continues) throw new Error("not supported yet");
  return inMemory();
}
