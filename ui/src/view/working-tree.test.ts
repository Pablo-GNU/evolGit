import { expect, it, vi } from "vitest";
import statusFixture from "../../../src-tauri/tests/fixtures/ipc/status.json";
import { createCooldown } from "../guard";
import type { IpcClient, IpcResult } from "../ipc/client";
import { parseWorktreeStatusDto } from "../ipc/guards";
import type { WorktreeDiffDto, WorktreeStatusDto } from "../ipc/types";
import { bulkAction, createWorkingTree, hunkAction, patchParts, splitRows, workingFiles } from "./working-tree";
import { createStaging } from "./staging";

const status = parseWorktreeStatusDto(statusFixture);
const file = { path: { raw: "YS50eHQ=", display: "src/a.txt" }, kind: "modified" as const };
const other = { path: { raw: "Yi50eHQ=", display: "src/b.txt" }, kind: "modified" as const };
const withStatus = (groups: Partial<WorktreeStatusDto["groups"]>): WorktreeStatusDto => ({
  ...status, groups: { staged: [], unstaged: [], untracked: [], conflicted: [], ...groups },
});
const target = { repositoryId: "tab", worktreePathRaw: "selected-worktree" };
const hunk = { oldStart: 2, oldLines: 3, newStart: 2, newLines: 2,
  text: "@@ -2,3 +2,2 @@ section\n same\n-old first\n-old second\n+new\n\\ No newline at end of file\n" };
const patch = (side: "staged" | "unstaged", review: string): WorktreeDiffDto => ({
  side, path: file.path, hunkReview: review, content: { kind: "patch", header: "", hunks: [hunk] },
});

it("merges each raw path into one section and switches Stage all only when all files are fully staged", () => {
  const files = workingFiles(withStatus({ staged: [file], unstaged: [file], untracked: [other.path] }));
  expect(files.map(({ key, name, sides, state, action }) => ({ key, name, sides, state, action }))).toEqual([
    { key: file.path.raw, name: "a.txt", sides: ["staged", "unstaged"], state: "Partially staged",
      action: { direction: "stage", scope: { kind: "file", pathRaw: file.path.raw }, description: "file", fileName: "a.txt" } },
    { key: other.path.raw, name: "b.txt", sides: ["untracked"], state: "Untracked",
      action: { direction: "stage", scope: { kind: "file", pathRaw: other.path.raw }, description: "file", fileName: "b.txt" } },
  ]);
  expect(bulkAction(files)).toEqual({ direction: "stage", scope: { kind: "all" }, description: "2 files" });
  const staged = workingFiles(withStatus({ staged: [file, other] }));
  expect(staged[0]!.action.direction).toBe("unstage");
  expect(bulkAction(staged)).toEqual({ direction: "unstage", scope: { kind: "all" }, description: "2 files" });
  expect(bulkAction(workingFiles(withStatus({})))).toBeUndefined();
});

it("opens the first file by default, keeps the selected path and layout, and isolates tabs", async () => {
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockResolvedValue({ ok: true, value: patch("unstaged", "review") });
  const a = createWorkingTree(target, read, vi.fn());
  const b = createWorkingTree({ ...target, repositoryId: "other-tab" }, read, vi.fn());
  const both = withStatus({ unstaged: [file, other] });
  await a.update(both, "original");
  expect(read.mock.calls.map(([r]) => r)).toEqual([{ ...target, pathRaw: file.path.raw, side: "unstaged", snapshotToken: "original" }]);
  await b.update(both);
  expect(a.expanded(file.path.raw)).toBe(true);
  expect(a.expanded(other.path.raw)).toBe(false);
  a.setLayout("split");
  await a.expandAll(true);
  expect(read.mock.calls.at(-1)?.[0]).toEqual({ ...target, pathRaw: other.path.raw, side: "unstaged", snapshotToken: "original" });
  expect(a.files().map(({ key }) => a.expanded(key))).toEqual([true, true]);
  await a.expandAll(false);
  await a.toggle(other.path.raw);
  await a.update(withStatus({ staged: [other], unstaged: [file] }));
  expect(a.files().map(({ key }) => [key, a.expanded(key)])).toEqual([[file.path.raw, false], [other.path.raw, true]]);
  expect(a.selected(other.path.raw)).toBe(true);
  expect(a.layout()).toBe("split");
  expect(b.layout()).toBe("unified");
  expect(b.files().map(({ key }) => b.expanded(key))).toEqual([true, false]);
});

it("refreshes one stale lazy expansion under the new token without replaying a write", async () => {
  const both = withStatus({ unstaged: [file, other] });
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockImplementation(async (request) => {
    if (request.pathRaw === other.path.raw && request.snapshotToken === "before") {
      return { ok: false, error: { code: "stale_snapshot", message: "old" } };
    }
    return { ok: true, value: { ...patch("unstaged", request.snapshotToken!), path: request.pathRaw === other.path.raw ? other.path : file.path } };
  });
  const write = vi.fn<IpcClient["worktreeStage"]>();
  const refresh = vi.fn(async () => { await tree.update(both, "fresh"); });
  const staging = createStaging({ target, write, refresh, changed: vi.fn(), cooldown: createCooldown(), snapshot: () => "before" });
  const tree = createWorkingTree(target, read, vi.fn(), staging.refreshDiff);
  await tree.update(both, "before");
  await tree.expandAll(true);
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(tree.diff(other.path.raw, "unstaged")).toMatchObject({ ok: true, value: { hunkReview: "fresh" } });
  expect(staging.notice()?.changedPath).toBe(other.path.raw);
  expect(write).not.toHaveBeenCalled();
});

it.each(["toggle", "Expand all"])("rechecks a loaded diff on reopen via %s after an external edit", async (via) => {
  const { runner, refresh, write } = staging();
  const status = withStatus({ untracked: [file.path] });
  const notes = (text: string): IpcResult<WorktreeDiffDto> => ({ ok: true, value: {
    path: file.path, side: "untracked", content: { kind: "untracked", text },
  } });
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockResolvedValue(notes("initial"));
  const tree = createWorkingTree(target, read, vi.fn(), runner.refreshDiff);
  refresh.mockImplementationOnce(async () => { await tree.update(status, "fresh"); });
  await tree.update(status, "before");
  expect(tree.diff(file.path.raw, "untracked")).toEqual(notes("initial"));
  read.mockResolvedValueOnce({ ok: false, error: { code: "stale_snapshot", message: "old" } })
    .mockResolvedValue(notes("initial\nG8"));
  await tree.toggle(file.path.raw);
  if (via === "toggle") await tree.toggle(file.path.raw);
  else await tree.expandAll(true);
  expect(read.mock.calls.map(([request]) => request.snapshotToken)).toEqual(["before", "before", "fresh"]);
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(tree.diff(file.path.raw, "untracked")).toEqual(notes("initial\nG8"));
  expect(runner.notice()).toEqual({ changedPath: file.path.raw,
    text: "a.txt changed on disk. The diff was refreshed. Review it before staging." });
  expect(write).not.toHaveBeenCalled();
});

it("bounds a continuously stale diff to one automatic refresh and announces manual Refresh once", async () => {
  const status = withStatus({ unstaged: [file] });
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockResolvedValue({ ok: false, error: { code: "stale_snapshot", message: "old" } });
  const write = vi.fn<IpcClient["worktreeStage"]>();
  const changed = vi.fn();
  const refresh = vi.fn(async () => {
    if (refresh.mock.calls.length > 1) throw new Error("unbounded refresh");
    await tree.update(status, "new");
  });
  const staging = createStaging({ target, write, refresh, changed, cooldown: createCooldown(), snapshot: () => "before" });
  const tree = createWorkingTree(target, read, vi.fn(), staging.refreshDiff);
  await tree.update(status, "before");
  for (let i = 0; i < 3; i++) {
    await tree.toggle(file.path.raw);
    await tree.toggle(file.path.raw);
  }
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(read).toHaveBeenCalledTimes(2);
  expect(staging.running()).toBe(false);
  expect(staging.notice()?.changedPath).toBe(file.path.raw);
  expect(changed.mock.calls.map(([text]) => text).filter(Boolean)).toEqual([
    "a.txt keeps changing on disk. Use Refresh (F5) when it settles.",
  ]);
  expect(write).not.toHaveBeenCalled();
  read.mockResolvedValue({ ok: true, value: patch("unstaged", "stable") });
  staging.clear();
  await tree.update(status, "manual");
  expect(tree.diff(file.path.raw, "unstaged")).toMatchObject({ ok: true, value: { hunkReview: "stable" } });
  expect(staging.notice()).toBeUndefined();
});

it("shares one automatic refresh across many stale files on Expand all", async () => {
  const files = [file, other, { ...file, path: { raw: "Yy50eHQ=", display: "src/c.txt" } }];
  const status = withStatus({ unstaged: files });
  const stale = { ok: false, error: { code: "stale_snapshot", message: "old" } } as const;
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockResolvedValueOnce({ ok: true, value: patch("unstaged", "initial") })
    .mockResolvedValue(stale);
  const write = vi.fn<IpcClient["worktreeStage"]>();
  const changed = vi.fn();
  const refresh = vi.fn(async () => {
    if (refresh.mock.calls.length > 1) throw new Error("unbounded refresh");
    await tree.update(status, "new");
  });
  const staging = createStaging({ target, write, refresh, changed, cooldown: createCooldown(), snapshot: () => "before" });
  const tree = createWorkingTree(target, read, vi.fn(), staging.refreshDiff);
  await tree.update(status, "before");
  await tree.expandAll(true);
  await tree.expandAll(false);
  await tree.expandAll(true);
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(read).toHaveBeenCalledTimes(files.length * 2);
  for (const entry of files) expect(tree.diff(entry.path.raw, "unstaged")).toEqual(stale);
  expect(changed.mock.calls.map(([text]) => text).filter(Boolean)).toEqual([
    "b.txt keeps changing on disk. Use Refresh (F5) when it settles.",
  ]);
  expect(write).not.toHaveBeenCalled();
});

it("re-reads a stale expansion skipped during a lock wait without retrying the write", async () => {
  const { runner, refresh, write, stageAll } = staging();
  const status = withStatus({ unstaged: [file, other] });
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockResolvedValue({ ok: true, value: patch("unstaged", "stable") });
  const tree = createWorkingTree(target, read, vi.fn(), runner.refreshDiff);
  await tree.update(status, "before");
  const stale = { ok: false, error: { code: "stale_snapshot", message: "old" } } as const;
  read.mockResolvedValueOnce(stale).mockResolvedValueOnce(stale);
  write.mockImplementationOnce(async (_, event) => {
    event({ attempt: 1, max: 5, path: "/repo/.git/index.lock" });
    await tree.toggle(other.path.raw);
    expect(tree.diff(other.path.raw, "unstaged")).toEqual(stale);
    expect(refresh).not.toHaveBeenCalled();
    return { ok: false, error: { code: "index_locked", message: "held" } };
  });
  await runner.run(stageAll);
  expect(runner.notice()?.retry).toBe(true);
  refresh.mockImplementationOnce(async () => { await tree.update(status, "fresh"); });
  await tree.toggle(other.path.raw);
  await tree.toggle(other.path.raw);
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(tree.diff(other.path.raw, "unstaged")).toMatchObject({ ok: true, value: { hunkReview: "stable" } });
  expect(runner.notice()?.changedPath).toBe(other.path.raw);
  expect(write).toHaveBeenCalledTimes(1);
});

it("releases the worktree when refreshing a stale lazy diff rejects", async () => {
  const { runner, refresh, write, stageAll, staged } = staging();
  refresh.mockRejectedValueOnce(new Error("refresh failed"));
  await runner.refreshDiff(workingFiles(staged)[0]!, () => false);
  expect(runner.running()).toBe(false);
  expect(runner.notice()?.text).toContain("Refresh (F5)");
  write.mockResolvedValue({ ok: true, value: staged });
  await runner.run(stageAll);
  expect(write).toHaveBeenCalledTimes(1);
});

it("does not put a superseded diff or review back after a status refresh", async () => {
  let finish!: (value: IpcResult<WorktreeDiffDto>) => void;
  const read = vi.fn<IpcClient["worktreeDiff"]>()
    .mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }))
    .mockResolvedValueOnce({ ok: true, value: patch("staged", "fresh") });
  const tree = createWorkingTree(target, read, vi.fn());
  const pending = tree.update(withStatus({ unstaged: [file] }));
  await tree.update(withStatus({ staged: [file] }));
  finish({ ok: true, value: patch("unstaged", "expired") });
  await pending;
  expect(tree.diff(file.path.raw, "unstaged")).toBeUndefined();
  expect(tree.diff(file.path.raw, "staged")).toEqual({ ok: true, value: patch("staged", "fresh") });
});

it("shows the exact range and lines in both layouts and stages only a reviewed patch hunk", () => {
  const { range, rows } = patchParts(hunk);
  expect(range).toBe("@@ -2,3 +2,2 @@ section");
  expect(rows.map(({ kind, old, next, text }) => [kind, old, next, text])).toEqual([
    [" ", 2, 2, "same"], ["-", 3, undefined, "old first"], ["-", 4, undefined, "old second"],
    ["+", undefined, 3, "new"], ["\\", undefined, undefined, "\\ No newline at end of file"],
  ]);
  expect(splitRows(rows)).toEqual([[rows[0], rows[0]], [rows[1], rows[3]], [rows[2], undefined], [undefined, rows[4]]]);
  expect(hunkAction(patch("unstaged", "before"), 0, "a.txt")).toEqual({ direction: "stage",
    scope: { kind: "hunk", pathRaw: file.path.raw, index: 0, review: "before" }, description: "hunk 1", fileName: "a.txt" });
  expect(hunkAction(patch("staged", "after"), 0, "a.txt")?.direction).toBe("unstage");
  const { hunkReview: _, ...notReviewed } = patch("staged", "after");
  expect(hunkAction(notReviewed, 0, "a.txt")).toBeUndefined();
  expect(hunkAction({ side: "untracked", path: file.path, content: { kind: "untracked", text: "+contents\n" } }, 0, "a.txt")).toBeUndefined();
});

function staging() {
  let now = 0;
  let token = "before";
  const write = vi.fn<IpcClient["worktreeStage"]>();
  const refresh = vi.fn(async (_status?: WorktreeStatusDto) => { token = "fresh"; });
  const changed = vi.fn();
  const stageAll = bulkAction(workingFiles(withStatus({ unstaged: [file] })))!;
  const staged = withStatus({ staged: [file] });
  const runner = createStaging({ target, write, refresh, changed, cooldown: createCooldown(() => now),
    snapshot: () => token });
  return { runner, write, refresh, changed, stageAll, staged, advance: (ms: number) => { now += ms; } };
}

it("counts lock waits, announces a terminal lock once without a counter, then retries the same scope through IPC", async () => {
  const { runner, write, refresh, changed, stageAll, staged, advance } = staging();
  const path = "/repo/.git/index.lock";
  write.mockImplementationOnce(async (_request, event) => {
    event({ attempt: 1, max: 5, path });
    event({ attempt: 2, max: 5, path });
    event({ event: "writeLocked", path });
    expect(runner.notice()).toEqual({ text: "Another Git process is using this repository (index.lock). Still busy", lockPath: path });
    return { ok: false, error: { code: "index_locked", message: "held" } };
  }).mockResolvedValueOnce({ ok: true, value: staged });
  await runner.run(stageAll);
  expect(changed.mock.calls.map(([text]) => text).filter(Boolean)).toEqual([
    "Another Git process is using this repository (index.lock). Retrying… attempt 1 of 5",
    "Another Git process is using this repository (index.lock). Retrying… attempt 2 of 5",
    "Another Git process is using this repository (index.lock). Still busy",
  ]);
  expect(runner.notice()).toMatchObject({ lockPath: path, retry: true });
  expect(refresh).not.toHaveBeenCalled();
  advance(599);
  await runner.retry();
  await runner.run(stageAll);
  expect(write).toHaveBeenCalledTimes(1);
  advance(1);
  await runner.retry();
  expect(write.mock.calls.map(([request]) => request)).toEqual(Array(2).fill({ ...target, direction: "stage", scope: { kind: "all" }, snapshotToken: "before" }));
  expect(refresh).toHaveBeenCalledExactlyOnceWith(staged);
  expect(runner.notice()).toBeUndefined();
  expect(changed.mock.calls.at(-1)?.[0]).toBe("Staged 1 file");
});

it("never substitutes a refreshed token for a stale hunk or bulk action", async () => {
  const { runner, write, refresh, changed, stageAll, advance } = staging();
  write.mockResolvedValue({ ok: false, error: { code: "stale_snapshot", message: "changed" } });
  const action = hunkAction(patch("unstaged", "old-patch"), 0, "a.txt")!;
  await runner.run(action);
  expect(runner.notice()).toEqual({
    text: "a.txt changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.",
    changedPath: file.path.raw,
  });
  expect(changed.mock.calls.at(-1)?.[0]).toBe(runner.notice()?.text);
  advance(600);
  await runner.retry();
  expect(write.mock.calls[0]?.[0]).toEqual({ ...target, direction: "stage", scope: action.scope, snapshotToken: "before" });
  expect(write).toHaveBeenCalledTimes(1);
  expect(refresh).toHaveBeenCalledTimes(1);
  await runner.run(stageAll);
  expect(runner.notice()?.retry).toBeUndefined();
  advance(600);
  await runner.retry();
  expect(write).toHaveBeenCalledTimes(2);
  await runner.run(stageAll);
  expect(write.mock.calls[2]?.[0]).toEqual({ ...target, direction: "stage", scope: { kind: "all" }, snapshotToken: "fresh" });
});

it.each(["file", "all"] as const)("keeps the original %s review on lock Retry and marks byte drift without replay", async (kind) => {
  const { runner, write, refresh, stageAll, advance } = staging();
  const action = kind === "all" ? stageAll : workingFiles(withStatus({ unstaged: [file] }))[0]!.action;
  write.mockResolvedValueOnce({ ok: false, error: { code: "index_locked", message: "held" } })
    .mockImplementationOnce(async (_, event) => {
      if (kind === "all") event({ event: "changed", path: file.path });
      return { ok: false, error: { code: "stale_snapshot", message: "changed" } };
    });
  await runner.run(action);
  advance(600);
  await runner.retry();
  expect(write.mock.calls.map(([r]) => r.snapshotToken)).toEqual(["before", "before"]);
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(runner.notice()).toEqual({
    text: "a.txt changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.",
    changedPath: file.path.raw,
  });
  advance(600);
  await runner.retry();
  expect(write).toHaveBeenCalledTimes(2);
});

it("reports an unreadable bulk target by name without a Changed badge or Retry", async () => {
  const { runner, write, stageAll } = staging();
  const message = "Cannot read locked.txt for staging. Nothing was staged. Check access, then refresh and review again.";
  write.mockResolvedValue({ ok: false, error: { code: "stage_unreadable", message } });
  await runner.run(stageAll);
  expect(runner.notice()).toEqual({ text: message });
});

it("refuses an overlapping write, then sends a deliberate Retry through the original review", async () => {
  const { runner, write, refresh, stageAll, advance } = staging();
  write.mockResolvedValue({ ok: false, error: { code: "write_busy", message: "busy" } });
  await runner.run(stageAll);
  expect(runner.notice()).toEqual({ text: "Another write is already running. Wait for it to finish, then review the changes again before retrying.", retry: true });
  expect(refresh).not.toHaveBeenCalled();
  await runner.retry();
  expect(write).toHaveBeenCalledTimes(1);
  advance(600);
  await runner.retry();
  expect(write.mock.calls[0]?.[0]).toEqual(write.mock.calls[1]?.[0]);
});

it("shows a generic review notice when no changed path is available", async () => {
  const { runner, write, refresh, stageAll, advance } = staging();
  write.mockResolvedValue({ ok: false, error: { code: "stale_snapshot", message: "changed" } });
  await runner.run(stageAll);
  expect(runner.notice()).toEqual({ text: "The working tree changed. Nothing was written. Review the refreshed changes." });
  advance(600);
  await runner.retry();
  expect(write).toHaveBeenCalledTimes(1);
  expect(refresh).toHaveBeenCalledTimes(1);
});
