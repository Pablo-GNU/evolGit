import type { IpcClient, IpcResult } from "../ipc/client";
import type { DiffSideDto, PatchHunkDto, StageDirectionDto, StageScopeDto, WorktreeDiffDto, WorktreeStageRequest, WorktreeStatusDto } from "../ipc/types";
import { conflictsFirst, statusSections, type StatusRow } from "./status";

export type TreeTarget = Pick<WorktreeStageRequest, "repositoryId" | "worktreePathRaw">;
export type Layout = "unified" | "split";
export interface StageAction { direction: StageDirectionDto; scope: StageScopeDto; description: string; fileName?: string }
export interface WorkingFile extends StatusRow {
  name: string;
  directory: string;
  sides: DiffSideDto[];
  state: string;
  action: StageAction;
}

export function workingFiles(status: WorktreeStatusDto): WorkingFile[] {
  const files = new Map<string, { row: StatusRow; sides: DiffSideDto[]; conflict: boolean }>();
  for (const section of conflictsFirst(statusSections(status))) {
    for (const row of section.rows) {
      let file = files.get(row.key);
      if (!file) files.set(row.key, file = { row, sides: [], conflict: section.id === "conflicted" });
      if (section.id !== "conflicted") file.sides.push(section.id);
    }
  }
  return [...files.values()].map(({ row, sides, conflict }) => {
    // Git's relative paths use / even on Windows; a backslash can be a literal filename on Linux.
    const slash = row.path.lastIndexOf("/") + 1;
    const name = row.path.slice(slash);
    const fullyStaged = !conflict && sides[0] === "staged" && sides.length === 1;
    const state = conflict ? "Conflicted" : sides.includes("untracked") ? "Untracked"
      : fullyStaged ? "Staged" : sides.includes("staged") ? "Partially staged" : "Unstaged";
    return { ...row, name, directory: row.path.slice(0, slash), sides, state,
      action: { direction: fullyStaged ? "unstage" : "stage", scope: { kind: "file", pathRaw: row.key }, description: "file", fileName: name } };
  });
}

export function bulkAction(files: readonly WorkingFile[]): StageAction | undefined {
  if (!files.length) return undefined;
  return { direction: files.every((file) => file.action.direction === "unstage") ? "unstage" : "stage",
    scope: { kind: "all" }, description: `${files.length} ${files.length === 1 ? "file" : "files"}` };
}

export function hunkAction(diff: WorktreeDiffDto, index: number, name: string): StageAction | undefined {
  if (diff.content.kind !== "patch" || !diff.content.hunks[index] || !diff.hunkReview || diff.side === "untracked") return undefined;
  return { direction: diff.side === "staged" ? "unstage" : "stage",
    scope: { kind: "hunk", pathRaw: diff.path.raw, index, review: diff.hunkReview }, description: `hunk ${index + 1}`, fileName: name };
}

export interface PatchRow { kind: string; old?: number; next?: number; text: string }
const lines = (text: string) => text.replace(/\n$/, "").split("\n");
export const untrackedRows = (text: string): PatchRow[] => text ? lines(text).map((text, index) => ({ kind: "+", next: index + 1, text })) : [];

export function patchParts(hunk: PatchHunkDto): { range: string; rows: PatchRow[] } {
  const [range = "", ...body] = lines(hunk.text);
  let old = hunk.oldStart;
  let next = hunk.newStart;
  const rows = body.map((line): PatchRow => {
    const kind = line[0] ?? "";
    if (kind === " ") return { kind, old: old++, next: next++, text: line.slice(1) };
    if (kind === "-") return { kind, old: old++, text: line.slice(1) };
    if (kind === "+") return { kind, next: next++, text: line.slice(1) };
    return { kind, text: line };
  });
  return { range, rows };
}

export function splitRows(rows: readonly PatchRow[]): [PatchRow | undefined, PatchRow | undefined][] {
  const pairs: ReturnType<typeof splitRows> = [];
  for (let i = 0; i < rows.length;) {
    const row = rows[i]!;
    if (row.kind !== "-") {
      // Git emits the no-newline marker on the side of the preceding line, not as another numbered row.
      const side = row.kind === "\\" ? rows[i - 1]?.kind : row.kind;
      pairs.push(side === " " ? [row, row] : side === "+" ? [undefined, row] : [row, undefined]);
      i++;
    } else {
      const before = [], after = [];
      while (rows[i]?.kind === "-") before.push(rows[i++]!);
      while (rows[i]?.kind === "+") after.push(rows[i++]!);
      for (let j = 0; j < Math.max(before.length, after.length); j++) pairs.push([before[j], after[j]]);
    }
  }
  return pairs;
}

// A fresh selected-worktree status invalidates old patch reviews, not the user's accordion or layout selection.
// Fetch only expanded files. The cache's identity fences in-flight reads from an older status.
export function createWorkingTree(target: TreeTarget, read: IpcClient["worktreeDiff"], changed: (key?: string) => void,
  refreshDiff?: (file: WorkingFile, stillStale: () => boolean) => Promise<"deferred" | void>) {
  type Diffs = Map<DiffSideDto, { value: IpcResult<WorktreeDiffDto>; deferred: boolean }>;
  let files: WorkingFile[] = [];
  let snapshotToken: string | undefined;
  let cache = new Map<string, Diffs>();
  const opened = new Set<string>();
  let current: string | undefined;
  let selectedHunk: string | undefined;
  let layout: Layout = "unified";

  function load(file: WorkingFile): Promise<void[]> {
    // Keep the last diff visible during revalidation. A new map per opening
    // prevents a slower read from an earlier opening overwriting this one.
    const entries: Diffs = new Map(cache.get(file.key));
    cache.set(file.key, entries);
    return Promise.all(file.sides.map(async (side) => {
      const cached = entries.get(side);
      // A stale replacement waits for manual Refresh, unless a write deferred the refresh.
      if (cached && !cached.deferred && !cached.value.ok && cached.value.error.code === "stale_snapshot") return;
      const value = await read({ ...target, pathRaw: file.key, side, ...(snapshotToken && { snapshotToken }) });
      if (cache.get(file.key) !== entries) return;
      let deferred = false;
      if (!value.ok && value.error.code === "stale_snapshot" && snapshotToken && refreshDiff) {
        if (current === file.key) selectedHunk = undefined;
        deferred = await refreshDiff(file, () => {
          const refreshed = cache.get(file.key);
          return refreshed !== entries && [...(refreshed?.values() ?? [])].some(
            (diff) => !diff.value.ok && diff.value.error.code === "stale_snapshot",
          );
        }) === "deferred";
        if (cache.get(file.key) !== entries) return;
      }
      entries.set(side, { value, deferred });
      if (opened.has(file.key)) changed(file.key);
    }));
  }
  function update(status: WorktreeStatusDto, token?: string) {
    snapshotToken = token;
    const first = !files.length;
    const refreshed = workingFiles(status);
    const remaining = new Map(refreshed.map((file) => [file.key, file]));
    // Status groups change when staging; the board does not move previously visible rows between groups.
    const ordered = files.flatMap(({ key }) => {
      const next = remaining.get(key);
      if (!next) return [];
      remaining.delete(key);
      return [next];
    });
    files = [...ordered, ...remaining.values()];
    const present = new Set(files.map((file) => file.key));
    for (const key of opened) if (!present.has(key)) opened.delete(key);
    if (current === undefined || !present.has(current)) {
      current = files[0]?.key;
      selectedHunk = undefined;
    }
    if (first && current !== undefined) opened.add(current);
    cache = new Map();
    changed();
    return Promise.all(files.filter(({ key }) => opened.has(key)).map(load));
  }
  function toggle(key: string) {
    const file = files.find((item) => item.key === key);
    if (!file) return;
    select(key);
    if (opened.has(key)) { opened.delete(key); changed(); return; }
    opened.add(key);
    changed();
    return load(file);
  }
  function expandAll(expand: boolean) {
    if (!expand) { opened.clear(); changed(); return; }
    const opening = files.filter(({ key }) => !opened.has(key));
    for (const { key } of opening) opened.add(key);
    changed();
    return Promise.all(opening.map(load));
  }
  function select(key: string, hunk?: string) {
    if (current === key && (hunk === undefined || selectedHunk === hunk)) return false;
    current = key;
    selectedHunk = hunk;
    return true;
  }
  return {
    files: () => files, layout: () => layout, selected: (key: string) => current === key,
    expanded: (key: string) => opened.has(key),
    selectedHunk: (key: string, hunk: string, first: boolean) => current === key && (selectedHunk === undefined ? first : selectedHunk === hunk),
    select(key: string, hunk?: string) { if (select(key, hunk)) changed(); },
    setLayout(value: Layout) { if (layout !== value) { layout = value; changed(); } },
    diff: (key: string, side: DiffSideDto) => cache.get(key)?.get(side)?.value,
    update, toggle, expandAll,
  };
}
export type WorkingTree = ReturnType<typeof createWorkingTree>;
