export type TrailTarget = "folder" | "root" | number;

export type TrailCrumb = {
  label: string;
  target: TrailTarget;
};

/** Trail from the Mac folder that held the image, through the disk root, into folders. */
export function volumeTrail(folderLabel: string | null, dirPath: readonly string[]): TrailCrumb[] {
  const crumbs: TrailCrumb[] = [];
  if (folderLabel) crumbs.push({ label: folderLabel, target: "folder" });
  crumbs.push({ label: "ROOT", target: "root" });
  dirPath.forEach((label, index) => crumbs.push({ label, target: index + 1 }));
  return crumbs;
}
