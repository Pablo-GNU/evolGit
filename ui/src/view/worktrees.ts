import type { WorktreeDto } from "../ipc/types";

export type BadgeId = "primary" | "linked" | "bare" | "detached" | "locked" | "prunable" | "missing";
export interface Badge { id: BadgeId; label: string; description: string }
export interface WorktreeItem {
  key: string;
  title: string;
  pathDisplay: string;
  badges: Badge[];
  selected: boolean;
}

export function directoryName(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts.at(-1) ?? path;
}

const shortOid = (oid: string | undefined) => oid?.slice(0, 7);

function title(worktree: WorktreeDto): string {
  if (worktree.detached) return ["detached", shortOid(worktree.head)].filter(Boolean).join(" ");
  if (worktree.branch) return worktree.branch.replace(/^refs\/heads\//, "");
  return directoryName(worktree.path.display);
}

function badges(worktree: WorktreeDto): Badge[] {
  const list: Badge[] = [];
  const add = (id: BadgeId, label: string, description = label) => list.push({ id, label, description });
  if (worktree.kind === "main") add("primary", "Primary", "Primary worktree");
  else if (worktree.kind === "linked") add("linked", "Linked", "Linked worktree");
  else add("bare", "Bare", "Bare repository, no working tree");
  if (worktree.detached) add("detached", "Detached", "Detached HEAD");
  if (worktree.locked) {
    add("locked", "Locked", worktree.locked.reason ? `Locked: ${worktree.locked.reason}` : "Locked");
  }
  if (worktree.prunable) {
    const reason = worktree.prunable.reason ?? "Git can remove this stale worktree record";
    add("prunable", "Prunable", `Prunable: ${reason}`);
  }
  if (!worktree.existsOnDisk) add("missing", "Missing on disk", "Directory is missing on disk");
  return list;
}

export function worktreeItems(worktrees: WorktreeDto[], selectedRaw: string | undefined): WorktreeItem[] {
  return worktrees.map((worktree) => ({
    key: worktree.path.raw,
    title: title(worktree),
    pathDisplay: worktree.path.display,
    badges: badges(worktree),
    selected: worktree.path.raw === selectedRaw,
  }));
}

export function initialSelection(worktrees: WorktreeDto[]): string | undefined {
  const chosen = worktrees.find((item) => item.isSelectedRoot) ?? worktrees.find((item) => item.kind !== "bare") ?? worktrees[0];
  return chosen?.path.raw;
}
