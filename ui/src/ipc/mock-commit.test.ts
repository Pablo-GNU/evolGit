import { expect, it } from "vitest";
import { mockIpcClient as mock } from "./mock";
import type { CommitEventDto, CommitPlanDto } from "./types";

async function opened(path: string) {
  const repository = await mock.openRepository(path);
  if (!repository.ok) throw new Error(repository.error.code);
  const worktrees = await mock.listWorktrees(repository.value.id);
  if (!worktrees.ok) throw new Error(worktrees.error.code);
  const first = worktrees.value[0];
  if (!first) throw new Error("no worktree");
  return { id: repository.value.id, raw: first.path.raw };
}

it("answers the commit context with the staged files of the worktree status", async () => {
  const { id, raw } = await opened("/demo/main");
  const status = await mock.worktreeStatus(id, raw);
  const context = await mock.commitContext(id, raw);
  if (!status.ok || !context.ok) throw new Error("mock failed");
  expect(context.value.staged.counts.total).toBe(status.value.groups.staged.length);
  expect(context.value.staged.files).toEqual(status.value.groups.staged);
  expect(context.value.staged.counts.total).toBeGreaterThan(0);
});

it("answers nothing staged for a clean repository", async () => {
  const { id, raw } = await opened("/demo/clean");
  const context = await mock.commitContext(id, raw);
  expect(context.ok && context.value.staged.counts.total).toBe(0);
});

it("stages forty files in /demo/commit/many, so the composer's list has to scroll", async () => {
  const { id, raw } = await opened("/demo/commit/many");
  const context = await mock.commitContext(id, raw);
  expect(context.ok && context.value.staged.counts.total).toBe(40);
  expect(context.ok && context.value.staged.files).toHaveLength(40);
});

it("refuses a WSL path whose distribution is not enabled, as the real command does", async () => {
  const { id, raw } = await opened("/demo/wsl-unc");
  const context = await mock.commitContext(id, raw);
  expect(context.ok).toBe(false);
  if (!context.ok) expect(context.error.code).toBe("wsl_commit_unavailable");
});

const plan: CommitPlanDto = {
  message: "Add the parser", mode: "new", resetAuthor: false, skipHooks: false, signOff: false, signing: "followConfig",
  allowEmpty: false, coAuthors: [],
};

// Runs a commit and resolves with every event, "finished" last.
async function committed(path: string, message: string = plan.message) {
  const { id, raw } = await opened(path);
  const context = await mock.commitContext(id, raw);
  if (!context.ok) throw new Error(context.error.code);
  const events: CommitEventDto[] = [];
  const done = new Promise<void>((resolve) => {
    void mock.commit(id, raw, { ...plan, message }, context.value.snapshotToken, (event) => {
      events.push(event);
      if (event.event === "finished") resolve();
    }).then((started) => { if (!started.ok) resolve(); });
  });
  await done;
  return { id, raw, events };
}

it("previews the command of the plan without running anything", async () => {
  const { id, raw } = await opened("/demo/main");
  const preview = await mock.commitPreview(id, raw, plan);
  if (!preview.ok) throw new Error(preview.error.code);
  expect(preview.value.command).toMatch(/commit -F -$/);
  expect(preview.value.message).toBe("Add the parser\n");
  const empty = await mock.commitPreview(id, raw, { ...plan, message: " " });
  expect(empty.ok).toBe(false);
  if (!empty.ok) expect(empty.error.code).toBe("invalid_commit_plan");
});

it("commits with a few output events and a committed result, after which nothing is staged", async () => {
  const { id, raw, events } = await committed("/demo/main");
  expect(events.map((event) => event.event)).toEqual(["output", "output", "finished"]);
  expect(events.at(-1)).toMatchObject({ event: "finished", result: { outcome: "committed", head: { state: "commit" } } });
  const context = await mock.commitContext(id, raw);
  expect(context.ok && context.value.staged.counts.total).toBe(0);
});

it("refuses a commit with an empty message, and a token that was never issued, before starting", async () => {
  const { id, raw } = await opened("/demo/main");
  const context = await mock.commitContext(id, raw);
  if (!context.ok) throw new Error("context");
  const empty = await mock.commit(id, raw, { ...plan, message: "" }, context.value.snapshotToken, () => {});
  expect(!empty.ok && empty.error.code).toBe("invalid_commit_plan");
  const stale = await mock.commit(id, raw, plan, "not-the-token", () => {});
  expect(!stale.ok && stale.error.code).toBe("stale_snapshot");
});

it("fails the hook of /demo/commit/hook with Git's output, and commits nothing", async () => {
  const { id, raw, events } = await committed("/demo/commit/hook");
  expect(events.at(-1)).toMatchObject({ event: "finished", result: { outcome: "failed", code: 1 } });
  const context = await mock.commitContext(id, raw);
  expect(context.ok && context.value.staged.counts.total).toBeGreaterThan(0);
});

it("refuses /demo/commit/identity with identity_unset as the finished event", async () => {
  const { events } = await committed("/demo/commit/identity");
  expect(events.at(-1)).toMatchObject({ event: "finished", result: { outcome: "error", code: "identity_unset" } });
});

it("makes the staged set of /demo/commit/stale change under the editor once: stale first, then the re-read token commits", async () => {
  const { id, raw } = await opened("/demo/commit/stale");
  const before = await mock.commitContext(id, raw);
  if (!before.ok) throw new Error("context");
  const run = async (token: string) => {
    const events: CommitEventDto[] = [];
    const finished = new Promise<void>((resolve) => {
      void mock.commit(id, raw, plan, token, (event) => { events.push(event); if (event.event === "finished") resolve(); });
    });
    await finished;
    return events.at(-1);
  };
  expect(await run(before.value.snapshotToken)).toMatchObject({ event: "finished", result: { outcome: "error", code: "stale_snapshot" } });
  const after = await mock.commitContext(id, raw);
  if (!after.ok) throw new Error("context");
  expect(after.value.staged.counts.total).toBe(before.value.staged.counts.total + 1);
  expect(await run(after.value.snapshotToken)).toMatchObject({ result: { outcome: "committed" } });
});

it("runs /demo/commit/slow until Cancel, then reports the stop", async () => {
  const { id, raw } = await opened("/demo/commit/slow");
  const context = await mock.commitContext(id, raw);
  if (!context.ok) throw new Error("context");
  const events: CommitEventDto[] = [];
  const started = await mock.commit(id, raw, plan, context.value.snapshotToken, (event) => events.push(event));
  if (!started.ok) throw new Error(started.error.code);
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(events.some((event) => event.event === "finished")).toBe(false);
  expect((await mock.cancelCommit(started.value.operationId)).ok).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(events.at(-1)).toMatchObject({ event: "finished", result: { outcome: "cancelled", headMoved: false } });
  expect((await mock.cancelCommit(started.value.operationId)).ok).toBe(false);
});
