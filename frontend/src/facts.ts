import { bytesOf, characters, displayBytes, type FileChange } from "./contract";

export const modeLabels = { "100644": "Regular file", "100755": "Executable file", "120000": "Symbolic link", "160000": "Submodule" } as const;

export type Fact = { label: string; path?: string };

const modeText = (mode: keyof typeof modeLabels) => `${modeLabels[mode]} (${mode})`;

// Whether one unbroken run of letters and marks has Latin letters and also
// Cyrillic or Greek ones. A byte that is not a character ends a run.
function mixesScripts(hex: string) {
  const text = characters(bytesOf(hex)).map(char => typeof char === "string" ? char : " ").join("");
  return (text.match(/[\p{L}\p{M}]+/gu) ?? []).some(run =>
    /(?=\p{L})\p{Script=Latin}/u.test(run) && /(?=\p{L})[\p{Script=Cyrillic}\p{Script=Greek}]/u.test(run));
}

/** What is notable about a file beyond its new path, which the heading has. */
export function facts({ oldPath, newPath, oldMode, newMode }: FileChange): Fact[] {
  const found: Fact[] = [];
  if (oldPath !== null && newPath !== null && oldPath !== newPath) {
    const old = displayBytes(oldPath);
    found.push({ label: "Renamed from", path: old });
    if (old.normalize("NFC") === displayBytes(newPath).normalize("NFC")) found.push({ label: "The names look the same, but their characters are different." });
  }
  if (oldMode !== null && newMode !== null) {
    if (oldMode !== newMode) found.push({ label: `Mode changed from ${modeText(oldMode)} to ${modeText(newMode)}` });
  } else {
    // An added or deleted file that is not a regular one.
    const only = oldMode ?? newMode;
    if (only !== null && only !== "100644") found.push({ label: `Mode ${modeText(only)}` });
  }
  if ([oldPath, newPath].some(path => path !== null && mixesScripts(path))) found.push({ label: "This path mixes Latin letters with Cyrillic or Greek ones, which can look the same." });
  return found;
}

// A change without a diff. The backend sends this for a changed type, without
// comparing content, and otherwise only for files whose object is the same.
export function metadataNote(change: FileChange["change"]) {
  if (change === "type-changed") return "The type of this file changed, so there is no text diff.";
  if (change === "mode-changed") return "The content is the same. Only the mode changed.";
  if (change === "renamed") return "The content is the same, so there is no text diff.";
  return "No text diff is available for this change.";
}
