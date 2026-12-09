import type { ConflictDto, FileChangeDto, PathDto, WorktreeStatusDto } from "../ipc/types";

export type SectionId = "staged" | "unstaged" | "untracked" | "conflicted";
export interface StatusRow {
  key: string;
  letter: string;
  label: string;
  path: string;
  originalPath?: string;
  text: string;
}
export interface StatusSection { id: SectionId; title: string; count: number; rows: StatusRow[] }

export const PAGE_SIZE = 500;

const changeWords: Record<FileChangeDto["kind"], [letter: string, label: string]> = {
  unmodified: ["·", "Unmodified"],
  modified: ["M", "Modified"],
  typeChanged: ["T", "Type changed"],
  added: ["A", "Added"],
  deleted: ["D", "Deleted"],
  renamed: ["R", "Renamed"],
  copied: ["C", "Copied"],
  updatedUnmerged: ["U", "Unmerged"],
};

const conflictWords: Record<ConflictDto["kind"], string> = {
  bothDeleted: "Both deleted",
  addedByUs: "Added by us",
  deletedByThem: "Deleted by them",
  addedByThem: "Added by them",
  deletedByUs: "Deleted by us",
  bothAdded: "Added by both",
  bothModified: "Both modified",
};

export function changeRow(item: FileChangeDto): StatusRow {
  const [letter, label] = changeWords[item.kind];
  const base = { key: item.path.raw, letter, label, path: item.path.display };
  if (!item.originalPath) return { ...base, text: base.path };
  const originalPath = item.originalPath.display;
  return { ...base, originalPath, text: `${originalPath} → ${base.path}` };
}

const untracked = (path: PathDto): StatusRow =>
  ({ key: path.raw, letter: "?", label: "Untracked", path: path.display, text: path.display });

const conflict = (item: ConflictDto): StatusRow =>
  ({ key: item.path.raw, letter: "U", label: conflictWords[item.kind], path: item.path.display, text: item.path.display });

export function statusSections(status: WorktreeStatusDto): StatusSection[] {
  const { staged, unstaged, untracked: files, conflicted } = status.groups;
  const sections: StatusSection[] = [
    { id: "staged", title: "Staged changes", count: staged.length, rows: staged.map(changeRow) },
    { id: "unstaged", title: "Unstaged changes", count: unstaged.length, rows: unstaged.map(changeRow) },
    { id: "untracked", title: "Untracked files", count: files.length, rows: files.map(untracked) },
    { id: "conflicted", title: "Conflicts", count: conflicted.length, rows: conflicted.map(conflict) },
  ];
  return sections.filter((section) => section.count > 0);
}

export function conflictsFirst(sections: StatusSection[]): StatusSection[] {
  return [...sections.filter((s) => s.id === "conflicted"), ...sections.filter((s) => s.id !== "conflicted")];
}

// Distinct raw paths of everything that differs from HEAD: staged, unstaged, conflicted and untracked.
export function changedPaths(status: WorktreeStatusDto): Set<string> {
  const { staged, unstaged, untracked: files, conflicted } = status.groups;
  const raws = new Set([...staged, ...unstaged, ...conflicted].map((item) => item.path.raw));
  for (const path of files) raws.add(path.raw);
  return raws;
}

export function changeSummary(status: WorktreeStatusDto): string {
  const count = changedPaths(status).size;
  if (count === 0) return "No changes";
  return `${count} changed ${count === 1 ? "file" : "files"}`;
}

export interface RowWindow<T> {
  rows: T[];
  hidden: number;
  nextLimit: number;
  moreLabel?: string;
  moreDescription?: string;
}

export function windowRows<T>(rows: T[], limit: number): RowWindow<T> {
  const hidden = Math.max(0, rows.length - limit);
  const shown = { rows: rows.slice(0, limit), hidden, nextLimit: limit + PAGE_SIZE };
  if (hidden === 0) return shown;
  return {
    ...shown,
    moreLabel: `Show ${Math.min(PAGE_SIZE, hidden)} more`,
    moreDescription: `${hidden} more rows hidden`,
  };
}
