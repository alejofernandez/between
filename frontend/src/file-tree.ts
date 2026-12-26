// The changed files as a tree, returned as a flat list of rows (US-044). Nothing
// here is recursive: a path can have thousands of folders.
import { displayBytes, type FileChange } from "./contract";

export const maxDepth = 8;

export type Named = { file: FileChange; hex: string; path: string; folded: string };

// A row of a folder. `path` holds its bytes from the start up to `end`, and its
// name begins at `start`. Folders that hold only one folder share a row, so
// there are never more rows of folders than twice the files.
type Folder = { path: string; start: number; end: number; folders: Map<string, Folder>; items: (Folder | Named)[] };
export type Tree = Folder;

export type FolderRow = { kind: "folder"; key: string; name: string; depth: number; open: boolean; marked: boolean };
export type FileRow = { kind: "file"; file: FileChange; name: string; path: string; depth: number };
export type TreeRow = FolderRow | FileRow;

// The shown path of each file, computed once for a list.
export function namedFiles(files: readonly FileChange[]): Named[] {
  return files.map(file => {
    const hex = (file.newPath ?? file.oldPath)!;
    const path = displayBytes(hex);
    return { file, hex, path, folded: folded(path) };
  });
}

// The text in one form for the filter: composed, and without case. The small
// sigma has a form of its own at the end of a word, which is the same letter.
// A Korean syllable is then taken apart into its letters, so that one that is
// still being typed, without its final consonant, finds the complete one.
const folded = (text: string) => text.normalize("NFC")
  .replace(/[\uac00-\ud7a3]/g, syllable => syllable.normalize("NFD"))
  .toLowerCase().replaceAll("ς", "σ");

export function matching(files: Named[], filter: string) {
  const text = folded(filter);
  return text ? files.filter(file => file.folded.includes(text)) : files;
}

// Where the next byte `/` begins, or -1. Every byte is two digits, so `2f` at an
// odd position is a part of two other bytes.
function nextSlash(hex: string, from: number) {
  for (let at = from; at < hex.length; at += 2) if (hex[at] === "2" && hex[at + 1] === "f") return at;
  return -1;
}

// How many digits of the folder's name, in whole parts, the path has too.
function shared(folder: Folder, hex: string, end: number) {
  const length = Math.min(folder.end, end) - folder.start;
  let whole = 0;
  for (let at = 0; at < length; at += 2) {
    const first = folder.path[folder.start + at], second = folder.path[folder.start + at + 1];
    if (first !== hex[folder.start + at] || second !== hex[folder.start + at + 1]) break;
    if (first === "2" && second === "f") whole = at + 2;
  }
  return whole;
}

const firstPart = (path: string, from: number) => path.slice(from, nextSlash(path, from));

// The files keep the order in which they were given, so a folder is where its
// first file is. The work grows with the total length of the paths.
export function buildTree(files: Named[]): Tree {
  const root: Folder = { path: "", start: 0, end: 0, folders: new Map(), items: [] };
  for (const file of files) {
    const { hex } = file;
    // The folders of a path end after its last `/`.
    let end = 0;
    for (let at = nextSlash(hex, 0); at >= 0; at = nextSlash(hex, at + 2)) end = at + 2;
    let folder = root;
    while (folder.end < end) {
      const part = firstPart(hex, folder.end);
      let next = folder.folders.get(part);
      if (!next) {
        next = { path: hex, start: folder.end, end, folders: new Map(), items: [] };
        folder.folders.set(part, next);
        folder.items.push(next);
      } else {
        const middle = next.start + shared(next, hex, end);
        if (middle < next.end) {
          // The path leaves this row in its middle. The row keeps its place with
          // the first part of its name, and the rest moves below it.
          const rest: Folder = { ...next, start: middle };
          next.end = middle;
          next.folders = new Map([[firstPart(rest.path, middle), rest]]);
          next.items = [rest];
        }
      }
      folder = next;
    }
    folder.items.push(file);
  }
  return root;
}

// The rows from top to bottom. A folder is recognized by the bytes of its path.
// `selected` is the path of the selected file, to mark the closed folder of it.
// During a filter every folder with a result is open, and `closed` is not read.
export function treeRows(tree: Tree, closed: ReadonlySet<string>, selected: string | null, filtering = false): TreeRow[] {
  const rows: TreeRow[] = [];
  const open = [{ items: tree.items, next: 0 }];
  while (open.length > 0) {
    const current = open[open.length - 1];
    if (current.next === current.items.length) { open.pop(); continue; }
    const item = current.items[current.next++];
    const depth = Math.min(open.length - 1, maxDepth);
    if ("file" in item) {
      // No byte other than `/` is shown as `/`.
      rows.push({ kind: "file", file: item.file, path: item.path, name: item.path.slice(item.path.lastIndexOf("/") + 1), depth });
      continue;
    }
    const key = item.path.slice(0, item.end);
    const shown = filtering || !closed.has(key);
    rows.push({ kind: "folder", key, name: displayBytes(item.path.slice(item.start, item.end - 2)), depth, open: shown, marked: !shown && selected !== null && selected.startsWith(key) });
    if (shown) open.push({ items: item.items, next: 0 });
  }
  return rows;
}
