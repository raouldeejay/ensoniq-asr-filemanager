/**
 * Suggest the folder that stands in for a floppy a bank names, from the disk label.
 * The same letters and digits win; otherwise the one folder with the same trailing number
 * (WBOY103 -> WB103). Returns -1 when nothing fits or several folders fit.
 */
export function guessRootFolder(label: string, folders: string[][]): number {
  const key = (text: string) => text.toUpperCase().replace(/[^A-Z0-9]/g, "");
  const tail = (text: string) => /(\d+)$/.exec(key(text))?.[1];
  const last = (folder: string[]) => folder[folder.length - 1] ?? "";

  const exact = folders.findIndex((folder) => key(last(folder)) === key(label));
  if (exact >= 0) return exact;

  const number = tail(label);
  if (!number) return -1;
  const matches = folders
    .map((folder, index) => ({ index, number: tail(last(folder)) }))
    .filter((hit) => hit.number === number);
  return matches.length === 1 ? matches[0].index : -1;
}

export type RemapRootChoice = {
  /** Folder names from the volume root; empty means the disk root. */
  path: string[];
  label: string;
};

function samePath(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((part, i) => part === b[i]);
}

function pathKey(path: string[]): string {
  return path.join("\0");
}

/**
 * Choices for "remap banks relative to this folder": disk root, then every folder on the
 * disk (shallow first). Ancestors of `currentPath` stay selectable even when the user is
 * deep inside a tree — remapping often needs a parent that stands in for the old disk.
 */
export function remapRootChoices(
  currentPath: string[],
  folders: string[][],
): RemapRootChoice[] {
  const seen = new Set<string>();
  const out: RemapRootChoice[] = [];
  const push = (path: string[], label: string) => {
    const key = pathKey(path);
    if (seen.has(key)) return;
    seen.add(key);
    out.push({ path, label });
  };

  push([], "This disk (root)");

  for (let depth = 1; depth <= currentPath.length; depth++) {
    const ancestor = currentPath.slice(0, depth);
    push(ancestor, ancestor.join(" / "));
  }

  const rest = folders
    .slice()
    .sort((a, b) => a.length - b.length || a.join("/").localeCompare(b.join("/")));
  for (const folder of rest) {
    push(folder, folder.join(" / "));
  }

  return out;
}

/** Index in `choices` for `currentPath`, or 0 (disk root) when it is empty. */
export function defaultRemapRootIndex(
  currentPath: string[],
  choices: RemapRootChoice[],
): number {
  const found = choices.findIndex((choice) => samePath(choice.path, currentPath));
  return found >= 0 ? found : 0;
}
