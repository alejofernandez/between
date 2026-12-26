import { displayBytes, type FileChange } from "./contract";

export const modeLabels = { "100644": "Regular file", "100755": "Executable file", "120000": "Symbolic link", "160000": "Submodule" } as const;

export type Fact = { label: string; path?: string };

const modeText = (mode: keyof typeof modeLabels) => `${modeLabels[mode]} (${mode})`;

/** What is notable about a file beyond its new path, which the heading has. */
export function facts({ oldPath, newPath, oldMode, newMode }: FileChange): Fact[] {
  const found: Fact[] = [];
  if (oldPath !== null && newPath !== null && oldPath !== newPath) found.push({ label: "Renamed from", path: displayBytes(oldPath) });
  if (oldMode !== null && newMode !== null) {
    if (oldMode !== newMode) found.push({ label: `Mode changed from ${modeText(oldMode)} to ${modeText(newMode)}` });
  } else {
    // An added or deleted file that is not a regular one.
    const only = oldMode ?? newMode;
    if (only !== null && only !== "100644") found.push({ label: `Mode ${modeText(only)}` });
  }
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
