// US-052: which files to load for the place where the panel is. No elements and
// no messages here. The channel decides when each of them is requested.
import type { FileChange } from "./contract";

/** Positions in the list, in the order of the panel: the first card that can be
 * seen and the last one, and those within one panel height around them. */
export type Near = { above: number; first: number; last: number; below: number };

const atStart = 3;

/** The files to load, the most urgent one first. `missing` is false for a file
 * that is loaded or collapsed. While `starting`, the reader has not moved, and
 * only the first files are loaded before anything else is measured. */
export function wantedFiles(files: readonly FileChange[], near: Near, missing: (fileId: string) => boolean, chosen?: string, starting = false): string[] {
  const from = (first: number, last: number) => files.slice(Math.max(first, 0), last + 1).map(file => file.id);
  const first = starting ? from(0, atStart - 1).filter(missing) : [];
  if (first.length > 0) return first;
  const ordered = [
    ...chosen === undefined ? [] : [chosen],
    ...from(near.first, near.last),
    ...from(near.last + 1, near.below),
    // The nearest one first.
    ...from(near.above, near.first - 1).reverse(),
  ];
  return [...new Set(ordered)].filter(missing);
}

/** The file of a new list that is shown in place of an earlier one. The IDs are
 * positions in one list, so it is found by its path. */
export function samePath(files: readonly FileChange[], earlier?: FileChange) {
  for (const path of [earlier?.newPath, earlier?.oldPath]) {
    const file = path && (files.find(file => file.newPath === path) ?? files.find(file => file.oldPath === path));
    if (file) return file;
  }
}
