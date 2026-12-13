// Working-tree fixtures (build:mock / dev:mock only). Keep the index and diff sides derived from the same
// changes: moving one reviewed hunk must not move its siblings, invent a patch for a binary, or stage another tree.
import actions from "../../../src-tauri/tests/fixtures/ipc/worktree-actions.json";
import type { IpcResult } from "./client";
import { parseIpcError } from "./guards";
import { newCommitState } from "./mock-commit";
import type {
  DiffContentDto, DiffSideDto, FileChangeDto, GroupsDto, IpcError, PatchHunkDto, PathDto, StageEventDto,
  WorktreeDiffDto, WorktreeDiffRequest, WorktreeStageRequest,
} from "./types";

type Kind = "peer" | "locked" | "write-locked" | "busy" | "stale" | "lazy" | "changing" | "reopen";
type Part = { staged: boolean; hunk?: PatchHunkDto };
type File = { change: FileChangeDto; parts: Part[]; text?: string; header?: string; binary?: true };
const lockPath = "/repo/.git/index.lock";
const wait = () => new Promise<void>((resolve) => setTimeout(resolve, 220));
const stageRefusal = (code: string) => {
  const error = actions.refusals.find((item) => item.code === code);
  if (!error) throw new Error(`Missing staging fixture: ${code}`);
  return parseIpcError(error);
};

export function mockWorkingTreeKind(path: string): Kind | "normal" | undefined {
  if (path === "/demo/working-tree") return "normal";
  return /^\/demo\/working-tree-(peer|locked|write-locked|busy|stale|lazy|changing|reopen)$/.exec(path)?.[1] as Kind | undefined;
}

function edit(line: number, before: string, after: string, staged = false): Part {
  return { staged, hunk: { oldStart: line, newStart: line, oldLines: 1, newLines: 1, text: `@@ -${line} +${line} @@\n-${before}\n+${after}\n` } };
}

export function createMockWorkingTree(worktree: PathDto, kind: Kind | "normal", linked: boolean, path: (display: string) => PathDto) {
  const create = (name: string, parts: Part[]): File => ({ change: { path: path(name), kind: "modified" }, parts });
  const notes = "New working notes\nSecond line\n";
  // Treat the rename as one reviewed file action throughout the mock; no hunk is available for its metadata.
  const files: File[] = linked ? [create("linked.txt", [edit(1, "old linked content", "new linked content")])] : [
    create("src/editor.ts", [edit(2, "old heading", "new heading", true), edit(12, "old editor", "new editor"), edit(30, "old footer", "new footer")]),
    { change: { path: path("docs/guide.md"), kind: "renamed", originalPath: path("docs/manual.md") }, parts: [{ staged: true }],
      header: "similarity index 100%\nrename from docs/manual.md\nrename to docs/guide.md\n" },
    { ...create("assets/logo.png", [{ staged: false }]), binary: true },
    { change: { path: path("notes.txt"), kind: "added" }, text: notes, parts: [{ staged: false,
      hunk: { oldStart: 0, oldLines: 0, newStart: 1, newLines: 2, text: "@@ -0,0 +1,2 @@\n+New working notes\n+Second line\n" } }] },
  ];
  let revision = 0;
  let first = true;
  const snapshot = (repositoryId: string) => `mock-working-tree:${repositoryId}:${worktree.raw}:${revision}`;
  const review = (repositoryId: string, pathRaw: string, side: DiffSideDto) => `${snapshot(repositoryId)}:${pathRaw}:${side}`;
  const sideOf = (file: File, part: Part): DiffSideDto => part.staged ? "staged" : file.text === undefined ? "unstaged" : "untracked";
  const onSide = (file: File, side: DiffSideDto) => file.parts.filter((part) => sideOf(file, part) === side);

  function groups(): GroupsDto {
    const staged = files.filter((file) => onSide(file, "staged").length).map((file) => file.change);
    const unstaged = files.filter((file) => onSide(file, "unstaged").length).map((file) => file.change);
    const untracked = files.filter((file) => onSide(file, "untracked").length).map((file) => file.change.path);
    return { staged, unstaged, untracked, conflicted: [] };
  }

  function diff(request: WorktreeDiffRequest): IpcResult<WorktreeDiffDto> {
    const { repositoryId, pathRaw, side, snapshotToken } = request;
    const file = files.find(({ change }) => change.path.raw === pathRaw);
    // A cold section changed before first expansion, unless a write already
    // refreshed the review. This scenario always expects a tokened read.
    if (kind === "changing" && file?.text !== undefined && revision < 2) {
      file.text = "Settled notes\n";
      revision++;
    }
    if (kind === "lazy" && revision === 0 && file?.text !== undefined) {
      file.text = "External notes\n";
      revision++;
    }
    if ((snapshotToken || kind === "lazy") && snapshotToken !== snapshot(repositoryId)) {
      return { ok: false, error: stageRefusal("stale_snapshot") };
    }
    const parts = file && onSide(file, side);
    if (!file || !parts?.length) return { ok: false, error: stageRefusal("stale_snapshot") };
    const { path, originalPath } = file.change;
    const hunks = parts.flatMap(({ hunk }) => hunk ? [hunk] : []);
    const content: DiffContentDto = side === "untracked" ? { kind: "untracked", text: file.text! }
      : file.binary ? { kind: "unavailable", reason: "binary" }
      : { kind: "patch", header: file.header ?? `--- ${file.text === undefined ? `a/${path.display}` : "/dev/null"}\n+++ b/${path.display}\n`, hunks };
    // The first response still contains the original notes; the next read needs a fresh review.
    if (kind === "reopen" && side === "untracked" && revision === 0) {
      file.text = "External notes\n";
      revision++;
    }
    return { ok: true, value: { side, path, ...(originalPath && { originalPath }), content,
      ...(content.kind === "patch" && hunks.length > 0 && { hunkReview: review(repositoryId, pathRaw, side) }) } };
  }

  async function stage(request: WorktreeStageRequest, onEvent: (event: StageEventDto) => void): Promise<IpcError | undefined> {
    const { repositoryId, scope, direction, snapshotToken } = request;
    if (snapshotToken !== snapshot(repositoryId)) return stageRefusal("stale_snapshot");
    const staged = direction === "stage";
    const selected = scope.kind === "all" ? files : files.filter(({ change }) => change.path.raw === scope.pathRaw);
    const parts = selected.flatMap((file) => file.parts.filter((part) => part.staged !== staged));
    if (scope.kind === "hunk") {
      const file = selected[0];
      const side = staged ? "unstaged" : "staged";
      const part = file && onSide(file, side)[scope.index];
      if (!part?.hunk || scope.review !== review(repositoryId, scope.pathRaw, side)) return stageRefusal("stale_snapshot");
      parts.splice(0, parts.length, part);
    }
    if (scope.kind !== "all" && !parts.length) return stageRefusal("stale_snapshot");
    if (first) {
      first = false;
      if (kind === "stale" && !linked) {
        files[0]!.parts[1] = edit(12, "old editor", "external edit");
        revision++;
        if (scope.kind === "all") onEvent({ event: "changed", path: files[0]!.change.path });
        return stageRefusal("stale_snapshot");
      }
      if (kind === "busy") return stageRefusal("write_busy");
      if (kind === "write-locked") {
        onEvent({ event: "writeLocked", path: lockPath });
        return stageRefusal("index_locked");
      }
      if (kind === "locked") {
        for (let attempt = 1; attempt <= 5; attempt++) {
          onEvent({ attempt, max: 5, path: lockPath });
          await wait();
        }
        return stageRefusal("index_locked");
      }
    }
    for (const part of parts) part.staged = staged;
    if (parts.length) revision++;
  }

  function committed() {
    for (const file of files) file.parts = file.parts.filter((part) => !part.staged);
    revision++;
  }

  return { groups, diff, snapshot, stage, committed, commit: newCommitState("ok") };
}
export type MockWorkingTree = ReturnType<typeof createMockWorkingTree>;
