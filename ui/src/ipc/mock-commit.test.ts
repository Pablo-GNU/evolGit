import { expect, it } from "vitest";
import { mockIpcClient as mock } from "./mock";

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

it("refuses a WSL path whose distribution is not enabled, as the real command does", async () => {
  const { id, raw } = await opened("/demo/wsl-unc");
  const context = await mock.commitContext(id, raw);
  expect(context.ok).toBe(false);
  if (!context.ok) expect(context.error.code).toBe("wsl_commit_unavailable");
});
