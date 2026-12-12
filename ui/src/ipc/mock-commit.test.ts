import { beforeEach, expect, it } from "vitest";
import { mockIpcClient as mock, resetMockIpc } from "./mock";
import type { CommitEventDto, CommitPlanDto } from "./types";

// Each test opens its own tabs: a repository keeps the tab and the state of the first open.
beforeEach(resetMockIpc);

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

const tipOf = async (path: string) => {
  const { id, raw } = await opened(path);
  const context = await mock.commitContext(id, raw);
  if (!context.ok) throw new Error(context.error.code);
  return { id, raw, context: context.value };
};
// Runs one commit with the given plan options and resolves with its last event.
async function run(path: string, over: Partial<CommitPlanDto>, message = "Amend the parser") {
  const { id, raw, context } = await tipOf(path);
  let last: CommitEventDto | undefined;
  const done = new Promise<void>((resolve) => {
    void mock.commit(id, raw, { ...plan, ...over, message }, context.snapshotToken, (event) => {
      last = event;
      if (event.event === "finished") resolve();
    }).then((started) => { if (!started.ok) resolve(); });
  });
  await done;
  return { id, raw, last };
}

it("previews the flags of every option in Git's order", async () => {
  const { id, raw } = await opened("/demo/main");
  const command = async (over: Partial<CommitPlanDto>) => {
    const preview = await mock.commitPreview(id, raw, { ...plan, ...over });
    if (!preview.ok) throw new Error(preview.error.code);
    return preview.value.command.replace(/^.* commit /, "commit ");
  };
  expect(await command({})).toBe("commit -F -");
  expect(await command({ mode: "amend" })).toBe("commit -F - --amend");
  expect(await command({ mode: "reword", resetAuthor: true })).toBe("commit -F - --amend --only --reset-author");
  expect(await command({ skipHooks: true, signOff: true, signing: "sign" })).toBe("commit -F - --no-verify -s -S");
  expect(await command({ signing: "noSign", allowEmpty: true })).toBe("commit -F - --no-gpg-sign --allow-empty");
});

it("has a local tip by default, a published one in /demo/commit/published and none in /demo/commit/unborn", async () => {
  const local = await tipOf("/demo/main");
  expect(local.context.tip).toMatchObject({ published: false, subject: expect.any(String) });
  expect(local.context.branch.upstream).toBeDefined();
  expect((await tipOf("/demo/commit/published")).context.tip?.published).toBe(true);
  expect((await tipOf("/demo/commit/unborn")).context.tip).toBeUndefined();
});

it("follows Git's configuration for signing: off by default, on in /demo/commit/signing", async () => {
  expect((await tipOf("/demo/main")).context.signing.gpgsign).toBe(false);
  expect((await tipOf("/demo/commit/signing")).context.signing.gpgsign).toBe(true);
});

it("an amend replaces the tip with the new message and consumes the staged changes", async () => {
  const { id, raw, last } = await run("/demo/main", { mode: "amend" }, "Amended subject\n\nAmended body");
  expect(last).toMatchObject({ event: "finished", result: { outcome: "committed" } });
  const context = await mock.commitContext(id, raw);
  if (!context.ok) throw new Error("context");
  expect(context.value.tip).toMatchObject({ subject: "Amended subject", body: "Amended body", published: false });
  expect(context.value.staged.counts.total).toBe(0);
});

it("a reword replaces the tip and keeps the staged changes", async () => {
  const { id, raw } = await run("/demo/main", { mode: "reword" }, "Reworded");
  const context = await mock.commitContext(id, raw);
  if (!context.ok) throw new Error("context");
  expect(context.value.tip?.subject).toBe("Reworded");
  expect(context.value.staged.counts.total).toBeGreaterThan(0);
});

it("amending a published tip leaves a local one", async () => {
  const { id, raw } = await run("/demo/commit/published", { mode: "amend" });
  const context = await mock.commitContext(id, raw);
  expect(context.ok && context.value.tip?.published).toBe(false);
});

it("a signed commit of /demo/commit/signing fails with the signature error, and an unsigned one goes through", async () => {
  const signed = await run("/demo/commit/signing", {});
  expect(signed.last).toMatchObject({ event: "finished", result: { outcome: "failed", code: 128 } });
  const followed = await run("/demo/commit/signing", { signing: "followConfig" });
  expect(followed.last).toMatchObject({ result: { outcome: "failed" } });
  const unsigned = await run("/demo/commit/signing", { signing: "noSign" });
  expect(unsigned.last).toMatchObject({ result: { outcome: "committed" } });
});

it("an empty commit goes through with nothing staged when it is allowed", async () => {
  const { last } = await run("/demo/clean", { allowEmpty: true }, "An empty commit");
  expect(last).toMatchObject({ result: { outcome: "committed" } });
});

// Every event of one commit, until its "finished" (or the refusal at the start).
async function events(path: string, over: Partial<CommitPlanDto> = {}, message = "Add the parser") {
  const { id, raw, context } = await tipOf(path);
  const all: CommitEventDto[] = [];
  const done = new Promise<void>((resolve) => {
    void mock.commit(id, raw, { ...plan, ...over, message }, context.snapshotToken, (event) => {
      all.push(event);
      if (event.event === "finished") resolve();
    }).then((started) => { if (!started.ok) resolve(); });
  });
  await done;
  return { id, raw, all };
}

it("streams the output of a hook that refuses in order, then Git's refusal with the retained tail", async () => {
  const { all } = await events("/demo/commit/hook");
  expect(all.map((event) => event.event)).toEqual(["output", "output", "finished"]);
  expect(all[0]).toMatchObject({ event: "output", seq: 0, stream: "stdout", text: "running pre-commit\n" });
  expect(all[1]).toMatchObject({ event: "output", seq: 1, stream: "stderr", text: "lint: 2 problems\n" });
  expect(all[2]).toMatchObject({ result: { outcome: "failed", code: 1, output: { truncated: false } } });
});

it("lets a refused hook through when the hooks are skipped, with no output", async () => {
  const { all } = await events("/demo/commit/hook", { skipHooks: true });
  expect(all.map((event) => event.event)).toEqual(["finished"]);
  expect(all[0]).toMatchObject({ result: { outcome: "committed" } });
});

it("prints what the hook says while /demo/commit/slow waits", async () => {
  const { id, raw, context } = await tipOf("/demo/commit/slow");
  const all: CommitEventDto[] = [];
  const started = await mock.commit(id, raw, plan, context.snapshotToken, (event) => all.push(event));
  if (!started.ok) throw new Error(started.error.code);
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(all.map((event) => event.event)).toEqual(["output", "output"]);
  expect(all.at(-1)).toMatchObject({ event: "output", text: "Waiting for lint checks to finish…\n" });
  await mock.cancelCommit(started.value.operationId);
});

it("counts the index lock attempts of /demo/commit/locked, refuses with index_locked, and lets the second try through", async () => {
  const { id, raw, context } = await tipOf("/demo/commit/locked");
  const run = async (token: string) => {
    const all: CommitEventDto[] = [];
    const done = new Promise<void>((resolve) => {
      void mock.commit(id, raw, plan, token, (event) => { all.push(event); if (event.event === "finished") resolve(); });
    });
    await done;
    return all;
  };
  const first = await run(context.snapshotToken);
  expect(first.filter((event) => event.event === "waitingForLock").map((event) => event.event === "waitingForLock" && [event.attempt, event.max]))
    .toEqual([[1, 3], [2, 3], [3, 3]]);
  expect(first.at(-1)).toMatchObject({ result: { outcome: "error", code: "index_locked" } });
  const again = await mock.commitContext(id, raw);
  if (!again.ok) throw new Error("context");
  expect((await run(again.value.snapshotToken)).at(-1)).toMatchObject({ result: { outcome: "committed" } });
});

it("changes the files of a reword through a hook in /demo/commit/hookedit, and commits anything else normally", async () => {
  const reword = await events("/demo/commit/hookedit", { mode: "reword" }, "Reworded");
  expect(reword.all.at(-1)).toMatchObject({ result: { outcome: "rewordChangedTree", newHead: expect.stringMatching(/^[0-9a-f]{40}$/) } });
  const plain = await events("/demo/commit/hookedit");
  expect(plain.all.at(-1)).toMatchObject({ result: { outcome: "committed" } });
});

it("streams past the cap of /demo/commit/capped: the stream stops, says so twice (as on WSL) and waits for Cancel", async () => {
  const { id, raw, context } = await tipOf("/demo/commit/capped");
  const all: CommitEventDto[] = [];
  const started = await mock.commit(id, raw, plan, context.snapshotToken, (event) => all.push(event));
  if (!started.ok) throw new Error(started.error.code);
  await new Promise((resolve) => setTimeout(resolve, 600));
  const kinds = all.map((event) => event.event);
  expect(kinds.filter((kind) => kind === "output")).toHaveLength(3);
  expect(all.filter((event) => event.event === "outputCapped")).toEqual([
    { event: "outputCapped", limitBytes: 60 }, { event: "outputCapped", limitBytes: 72 },
  ]);
  expect(kinds).not.toContain("finished");
  await mock.cancelCommit(started.value.operationId);
});

it("ends /demo/commit/cappedfail with a refusal whose retained tail is truncated", async () => {
  const { all } = await events("/demo/commit/cappedfail");
  expect(all.filter((event) => event.event === "outputCapped")).toHaveLength(2);
  expect(all.at(-1)).toMatchObject({ result: { outcome: "failed", code: 1, output: { truncated: true } } });
});

it("streams the signature error of /demo/commit/signing before Git's refusal, so the log has it in order", async () => {
  const { all } = await events("/demo/commit/signing", { signing: "sign" });
  expect(all.filter((event) => event.event === "output").map((event) => event.event === "output" && event.text))
    .toEqual(["error: gpg failed to sign the data\n", "fatal: failed to write commit object\n"]);
  expect(all.at(-1)).toMatchObject({ result: { outcome: "failed", code: 128 } });
});

// Cancel a commit that waits, and resolve with its final event.
async function stopped(path: string) {
  const { id, raw, context } = await tipOf(path);
  const all: CommitEventDto[] = [];
  const started = await mock.commit(id, raw, plan, context.snapshotToken, (event) => all.push(event));
  if (!started.ok) throw new Error(started.error.code);
  await new Promise((resolve) => setTimeout(resolve, 250));
  expect((await mock.cancelCommit(started.value.operationId)).ok).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 250));
  return all.at(-1);
}

it("ends a stopped /demo/commit/moved with HEAD moved, /demo/commit/indexchanged with the staged files changed, /demo/commit/stuck unfinished", async () => {
  expect(await stopped("/demo/commit/moved")).toMatchObject({ event: "finished", result: { outcome: "cancelled", headMoved: true } });
  expect(await stopped("/demo/commit/indexchanged")).toMatchObject({ result: { outcome: "cancelled", headMoved: false, indexChanged: true } });
  expect(await stopped("/demo/commit/stuck")).toMatchObject({ result: { outcome: "cancelIncomplete" } });
});

it("commits a reword of /demo/commit/unchecked without being able to check the tree", async () => {
  const reword = await events("/demo/commit/unchecked", { mode: "reword" }, "Reworded");
  expect(reword.all.at(-1)).toMatchObject({ result: { outcome: "committed", treeCheckFailed: true } });
  expect((await events("/demo/commit/unchecked")).all.at(-1)).toMatchObject({ result: { outcome: "committed", treeCheckFailed: false } });
});

it("refuses /demo/commit/busy because another commit of the repository is still running", async () => {
  const { id, raw, context } = await tipOf("/demo/commit/busy");
  const started = await mock.commit(id, raw, plan, context.snapshotToken, () => {});
  expect(!started.ok && started.error.code).toBe("commit_busy");
});

it("cannot preview in /demo/commit/nopreview, with a stable error", async () => {
  const { id, raw } = await opened("/demo/commit/nopreview");
  const preview = await mock.commitPreview(id, raw, plan);
  expect(!preview.ok && preview.error.code).toBe("agent_failed");
});
