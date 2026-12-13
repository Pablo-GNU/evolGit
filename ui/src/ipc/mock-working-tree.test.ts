import { beforeEach, expect, it } from "vitest";
import type { IpcResult } from "./client";
import { mockIpcClient as mock, resetMockIpc } from "./mock";
import type { CommitPlanDto, DiffSideDto, StageDirectionDto, StageEventDto, StageScopeDto } from "./types";

beforeEach(resetMockIpc);

function value<T>(result: IpcResult<T>): T {
  if (!result.ok) throw new Error(`${result.error.code}: ${result.error.message}`);
  return result.value;
}

const editor = "src/editor.ts";
const file = (path: string): StageScopeDto => ({ kind: "file", pathRaw: btoa(path) });
const all = { kind: "all" } as const;

async function open(path = "/demo/working-tree") {
  const repositoryId = value(await mock.openRepository(path)).id;
  const trees = value(await mock.listWorktrees(repositoryId));
  const select = (index = 0) => {
    const worktreePathRaw = trees[index]!.path.raw;
    const target = { repositoryId, worktreePathRaw };
    const status = async () => value(await mock.worktreeStatus(repositoryId, worktreePathRaw));
    const context = async () => value(await mock.commitContext(repositoryId, worktreePathRaw));
    const diff = (path: string, side: DiffSideDto) => mock.worktreeDiff({ ...target, pathRaw: btoa(path), side });
    const stage = async (direction: StageDirectionDto, scope: StageScopeDto, token?: string) => {
      const events: StageEventDto[] = [];
      const result = await mock.worktreeStage({ ...target, direction, scope, snapshotToken: token ?? (await context()).snapshotToken },
        (event) => events.push(event));
      return { result, events };
    };
    return { target, status, context, diff, stage };
  };
  return { select };
}

it("labels the primary and linked working trees with their own branches", async () => {
  const { select } = await open();
  for (const [index, name] of ["main", "topic"].entries()) {
    const status = await select(index).status();
    expect(status.worktree.path.display).toBe(`/repo/${name}`);
    expect(status.branch).toMatchObject({ head: { kind: "named", name }, upstream: `origin/${name}` });
  }
});

const refusal = (code: string, message: string) => ({ ok: false, error: { code, message } });
const stale = refusal("stale_snapshot", "The selected changes were not reviewed in this session or have been replaced; review them again before staging or unstaging");
const lockPath = "/repo/.git/index.lock";
const locked = refusal("index_locked", `Another Git process holds the index lock ${lockPath}. EvolGit does not remove it; wait for that process to finish, then retry`);

it("returns reviewed staged and unstaged hunks, and keeps text, binary and rename identities distinct", async () => {
  const tree = (await open()).select();
  const staged = value(await tree.diff(editor, "staged"));
  const unstaged = value(await tree.diff(editor, "unstaged"));
  expect(staged.path).toEqual({ display: editor, raw: btoa(editor) });
  expect(staged.content).toMatchObject({ kind: "patch", hunks: [{ oldStart: 2, newStart: 2, text: "@@ -2 +2 @@\n-old heading\n+new heading\n" }] });
  expect(unstaged.content).toMatchObject({ kind: "patch", hunks: [{ oldStart: 12 }, { oldStart: 30 }] });
  expect(staged.hunkReview).toBeTruthy();
  expect(unstaged.hunkReview).toBeTruthy();
  expect(staged.hunkReview).not.toBe(unstaged.hunkReview);
  expect(value(await tree.diff("assets/logo.png", "unstaged"))).toEqual({ side: "unstaged", path: { display: "assets/logo.png", raw: btoa("assets/logo.png") }, content: { kind: "unavailable", reason: "binary" } });
  expect(value(await tree.diff("notes.txt", "untracked")).content).toEqual({ kind: "untracked", text: "New working notes\nSecond line\n" });
  const rename = value(await tree.diff("docs/guide.md", "staged"));
  expect(rename.originalPath).toEqual({ display: "docs/manual.md", raw: btoa("docs/manual.md") });
  expect(rename.content).toEqual({ kind: "patch", header: "similarity index 100%\nrename from docs/manual.md\nrename to docs/guide.md\n", hunks: [] });
  expect(rename).not.toHaveProperty("hunkReview");
});

it("moves only the selected hunk, then stages and unstages files and the whole selected worktree", async () => {
  const tree = (await open()).select();
  const initial = await tree.status();
  const review = value(await tree.diff(editor, "unstaged")).hunkReview!;
  const hunk = { kind: "hunk", pathRaw: btoa(editor), index: 0, review } as const;
  const stage = await tree.stage("stage", hunk);
  expect(stage.events).toEqual([]);
  expect(value(stage.result)).toEqual(initial); // The file was already partially staged.
  expect(value(await tree.diff(editor, "staged")).content).toMatchObject({ hunks: [{ oldStart: 2 }, { oldStart: 12 }] });
  expect(value(await tree.diff(editor, "unstaged")).content).toMatchObject({ hunks: [{ oldStart: 30 }] });
  expect(await tree.stage("stage", hunk)).toEqual({ result: stale, events: [] });
  expect(value(await tree.diff(editor, "unstaged")).content).toMatchObject({ hunks: [{ oldStart: 30 }] });
  const stagedReview = value(await tree.diff(editor, "staged")).hunkReview!;
  expect(value((await tree.stage("unstage", { ...hunk, index: 1, review: stagedReview })).result)).toEqual(initial);
  expect(value(await tree.diff(editor, "unstaged")).content).toMatchObject({ hunks: [{ oldStart: 12 }, { oldStart: 30 }] });

  const notes = file("notes.txt");
  expect(value((await tree.stage("stage", notes)).result).groups.untracked).toEqual([]);
  expect((await tree.context()).staged.counts).toMatchObject({ total: 3, renamed: 1, added: 1, modified: 1 });
  expect(value((await tree.stage("unstage", notes)).result)).toEqual(initial);
  const staged = value((await tree.stage("stage", all)).result);
  expect(staged.groups.staged.map(({ path }) => path.display)).toEqual([editor, "docs/guide.md", "assets/logo.png", "notes.txt"]);
  expect(staged.groups.unstaged).toEqual([]);
  expect(staged.groups.untracked).toEqual([]);
  const unstaged = value((await tree.stage("unstage", all)).result);
  expect(unstaged.groups.staged).toEqual([]);
  expect(unstaged.groups.unstaged.map(({ path }) => path.display)).toEqual([editor, "docs/guide.md", "assets/logo.png"]);
  expect(unstaged.groups.untracked).toEqual(initial.groups.untracked);
  expect((await tree.context()).staged.counts.total).toBe(0);
});

it("isolates snapshots and writes by repository tab and by selected worktree", async () => {
  const repo = await open();
  const main = repo.select(), linked = repo.select(1), other = (await open("/demo/working-tree-peer")).select();
  const [linkedBefore, otherBefore, mainContext] = await Promise.all([linked.status(), other.status(), main.context()]);
  for (const tree of [linked, other]) {
    expect(await tree.stage("stage", all, mainContext.snapshotToken)).toEqual({ result: stale, events: [] });
  }
  expect((await linked.diff("linked.txt", "unstaged")).ok).toBe(true);
  expect(value((await main.stage("stage", all, mainContext.snapshotToken)).result).groups.staged).toHaveLength(4);
  expect(await main.stage("unstage", all, mainContext.snapshotToken)).toEqual({ result: stale, events: [] });
  expect(await linked.status()).toEqual(linkedBefore);
  expect(await other.status()).toEqual(otherBefore);
  expect((await linked.context()).staged.counts.total).toBe(0);
  expect((await other.context()).staged.counts.total).toBe(2);
});

it("commits only the selected index and keeps the linked worktree's staged changes and tip", async () => {
  const repo = await open();
  const main = repo.select(), linked = repo.select(1);
  value((await linked.stage("stage", all)).result);
  const linkedBefore = await linked.context();
  const { repositoryId, worktreePathRaw } = main.target;
  const plan: CommitPlanDto = {
    message: "Update heading and guide", mode: "new", resetAuthor: false, skipHooks: false, signOff: false,
    signing: "followConfig", allowEmpty: false, coAuthors: [],
  };
  const { snapshotToken } = await main.context();
  const finished = new Promise<string>((resolve, reject) => {
    void mock.commit(repositoryId, worktreePathRaw, plan, snapshotToken, (event) => {
      if (event.event === "finished") resolve(event.result.outcome);
    }).then(value).catch(reject);
  });
  expect(await finished).toBe("committed");
  const after = await main.context();
  expect(after.tip?.subject).toBe(plan.message);
  expect(after.staged.files).toEqual([]);
  expect(value(await main.diff(editor, "unstaged")).content).toMatchObject({ hunks: [{ oldStart: 12 }, { oldStart: 30 }] });
  expect(await linked.context()).toEqual(linkedBefore);
});

it.each([
  ["locked", locked, [1, 2, 3, 4, 5].map((attempt) => ({ attempt, max: 5, path: lockPath }))],
  ["write-locked", locked, [{ event: "writeLocked", path: lockPath }]],
  ["busy", refusal("write_busy", "Another write of this repository is still running"), []],
  ["stale", stale, [{ event: "changed", path: { display: editor, raw: btoa(editor) } }]],
])("refuses /demo/working-tree-%s without changing the index, then permits Retry", async (kind, result, events) => {
  const tree = (await open(`/demo/working-tree-${kind}`)).select();
  const before = await tree.status();
  const context = await tree.context();
  const firstDiff = await tree.diff(editor, "unstaged");
  expect(await tree.stage("stage", all, context.snapshotToken)).toEqual({ result, events });
  expect(await tree.status()).toEqual(before);
  const after = await tree.context();
  expect(after.staged).toEqual(context.staged);
  const afterDiff = await tree.diff(editor, "unstaged");
  if (kind === "stale") {
    expect(value(afterDiff).content).toMatchObject({ hunks: [
      { text: "@@ -12 +12 @@\n-old editor\n+external edit\n" }, { text: "@@ -30 +30 @@\n-old footer\n+new footer\n" },
    ] });
    expect(await tree.stage("stage", all, context.snapshotToken)).toEqual({ result: stale, events: [] });
  } else {
    expect(afterDiff).toEqual(firstDiff);
    expect(after.snapshotToken).toBe(context.snapshotToken);
  }
  const retry = await tree.stage("stage", all, kind === "stale" ? after.snapshotToken : context.snapshotToken);
  expect(retry.events).toEqual([]);
  expect(value(retry.result).groups.staged).toHaveLength(4);
});

it("offers only a read-only Discard reason, for bulk, file and reviewed hunk selections", async () => {
  const tree = (await open()).select();
  const before = await tree.status();
  const diff = value(await tree.diff(editor, "unstaged"));
  for (const scope of [all, { kind: "file", pathRaw: btoa(editor) },
    { kind: "hunk", side: "unstaged", pathRaw: btoa(editor), index: 0, review: diff.hunkReview! }] as const) {
    expect(value(await mock.worktreeDiscardPreview({ ...tree.target, selection: { scope } }))).toEqual({
      worktree: before.worktree.path, steps: [], excludedNewFiles: [], review: expect.any(String),
      recoveryUnavailableReason: "Discard is unavailable because exact Undo has not been proven on Windows and WSL.",
    });
  }
  expect(await tree.status()).toEqual(before);
  expect(await tree.diff(editor, "unstaged")).toEqual({ ok: true, value: diff });
});
