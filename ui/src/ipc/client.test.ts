import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { beforeEach, expect, it, vi } from "vitest";
import repository from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import openAnswers from "../../../src-tauri/tests/fixtures/ipc/open-repository.json";
import commitContexts from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import commitEvents from "../../../src-tauri/tests/fixtures/ipc/commit-events.json";
import commitPlans from "../../../src-tauri/tests/fixtures/ipc/commit-plan.json";
import commitPreview from "../../../src-tauri/tests/fixtures/ipc/commit-preview.json";
import commitStarted from "../../../src-tauri/tests/fixtures/ipc/commit-started.json";
import acceptHostKey from "../../../src-tauri/tests/fixtures/ipc/accept-host-key.json";
import cloneEvents from "../../../src-tauri/tests/fixtures/ipc/clone-events.json";
import clonePlans from "../../../src-tauri/tests/fixtures/ipc/clone-plan.json";
import cloneStarted from "../../../src-tauri/tests/fixtures/ipc/clone-started.json";
import environments from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import installAgent from "../../../src-tauri/tests/fixtures/ipc/install-agent.json";
import enableEnvironment from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import locationChecks from "../../../src-tauri/tests/fixtures/ipc/location-check.json";
import recents from "../../../src-tauri/tests/fixtures/ipc/recent-repositories.json";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import actions from "../../../src-tauri/tests/fixtures/ipc/worktree-actions.json";
import discard from "../../../src-tauri/tests/fixtures/ipc/worktree-discard.json";
import { tauriIpcClient as client } from "./client";
import type { CommitPlanDto } from "./types";

// A Channel the test can push messages into, like Tauri does for a running command.
const channels: { onmessage: (message: unknown) => void }[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
    constructor() { channels.push(this); }
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

beforeEach(() => {
  vi.resetAllMocks();
  channels.length = 0;
});

it("sends the reviewed worktree requests and validates responses, refusals and lock events", async () => {
  for (const [index, request] of actions.diffRequests.entries()) {
    const diff = actions.diffs[index];
    vi.mocked(invoke).mockResolvedValueOnce(diff);
    expect(await client.worktreeDiff(request as Parameters<typeof client.worktreeDiff>[0]))
      .toEqual({ ok: true, value: diff });
    expect(invoke).toHaveBeenLastCalledWith("worktree_diff", { request });
  }
  for (const request of actions.stageRequests) {
    const onEvent = vi.fn();
    vi.mocked(invoke).mockResolvedValueOnce(status);
    expect(await client.worktreeStage(request as Parameters<typeof client.worktreeStage>[0], onEvent))
      .toEqual({ ok: true, value: status });
    expect(invoke).toHaveBeenLastCalledWith("worktree_stage", { request, onEvent: channels.at(-1) });
    expect(onEvent).not.toHaveBeenCalled();
  }
  for (const error of actions.refusals) {
    const onEvent = vi.fn();
    const events = error.code === "index_locked" ? actions.events.slice(0, 2)
      : error.code === "stale_snapshot" ? actions.events.slice(2) : [];
    vi.mocked(invoke).mockImplementationOnce(async () => {
      for (const event of events) channels.at(-1)?.onmessage(event);
      channels.at(-1)?.onmessage({ ...actions.events[1], attempt: 2 });
      channels.at(-1)?.onmessage({ event: "changed", path: "not a path DTO" });
      throw error;
    });
    const request = actions.stageRequests[0] as Parameters<typeof client.worktreeStage>[0];
    expect(await client.worktreeStage(request, onEvent)).toEqual({ ok: false, error });
    expect(onEvent.mock.calls).toEqual(events.map((event) => [event]));
  }
});

it("accepts a worktree hunk shaped like real Git output", async () => {
  const request = actions.diffRequests[0] as Parameters<typeof client.worktreeDiff>[0];
  const diff = actions.diffs[0];
  vi.mocked(invoke).mockResolvedValueOnce(diff);
  const response = await client.worktreeDiff(request);
  expect(response.ok && response.value.content.kind === "patch" && response.value.content.hunks)
    .toEqual([{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, text: "@@ -1 +1 @@\n-base\n+dirty\n" }]);
});

it("rejects hunk reviews on non-patches and wait events outside their attempt bounds", async () => {
  const request = actions.diffRequests[1] as Parameters<typeof client.worktreeDiff>[0];
  vi.mocked(invoke).mockResolvedValueOnce({ ...actions.diffs[1], hunkReview: "not-a-patch-key" });
  expect(await client.worktreeDiff(request))
    .toEqual({ ok: false, error: { code: "internal_error", message: "Unexpected IPC failure" } });

  const stage = actions.stageRequests[0] as Parameters<typeof client.worktreeStage>[0];
  const onEvent = vi.fn();
  const valid = { attempt: 1, max: 5, path: "/repo/.git/index.lock" };
  vi.mocked(invoke).mockImplementationOnce(async () => {
    for (const attempt of [0, 6, 1]) channels.at(-1)?.onmessage({ ...valid, attempt });
    return status;
  });
  expect(await client.worktreeStage(stage, onEvent)).toEqual({ ok: true, value: status });
  expect(onEvent.mock.calls).toEqual([[valid]]);
});

it("sends typed discard requests and preserves preview, refusal and partial-result payloads", async () => {
  const request = discard.previewRequest as Parameters<typeof client.worktreeDiscardPreview>[0];
  const confirmation = discard.confirmRequest as Parameters<typeof client.worktreeDiscard>[0];
  vi.mocked(invoke).mockResolvedValueOnce(discard.preview);
  expect(await client.worktreeDiscardPreview(request)).toEqual({ ok: true, value: discard.preview });
  expect(invoke).toHaveBeenLastCalledWith("worktree_discard_preview", { request });

  const onEvent = vi.fn();
  vi.mocked(invoke).mockImplementationOnce(async () => {
    channels.at(-1)?.onmessage({ attempt: 0, max: 5, path: "/repo/.git/index.lock" });
    channels.at(-1)?.onmessage(discard.events[0]);
    return discard.partial;
  });
  expect(await client.worktreeDiscard(confirmation, onEvent)).toEqual({ ok: true, value: discard.partial });
  expect(invoke).toHaveBeenLastCalledWith("worktree_discard", { request: confirmation, onEvent: channels.at(-1) });
  expect(onEvent.mock.calls).toEqual(discard.events.map((event) => [event]));

  onEvent.mockClear();
  for (const error of discard.refusals) {
    vi.mocked(invoke).mockRejectedValueOnce(error);
    expect(await client.worktreeDiscard(confirmation, onEvent)).toEqual({ ok: false, error });
  }
  expect(onEvent).not.toHaveBeenCalled();
  vi.mocked(invoke).mockRejectedValueOnce(discard.refusals.at(-1));
  expect(await client.worktreeDiscardPreview(request)).toEqual({ ok: false, error: discard.refusals.at(-1) });

  vi.mocked(invoke).mockResolvedValueOnce({ ...discard.partial, unattemptedPaths: null });
  expect(await client.worktreeDiscard(confirmation, onEvent))
    .toEqual({ ok: false, error: { code: "internal_error", message: "Unexpected IPC failure" } });
});

it("preserves the original path of a renamed diff", async () => {
  const request = actions.diffRequests[2] as Parameters<typeof client.worktreeDiff>[0];
  vi.mocked(invoke).mockResolvedValueOnce(actions.diffs[2]);
  const response = await client.worktreeDiff(request);
  expect(response.ok && response.value.originalPath).toEqual({ display: "a", raw: "YQ==" });
});

it("accepts a hunk discard patch and a successful result without failure, but not null optionals", async () => {
  const request: Parameters<typeof client.worktreeDiscardPreview>[0] = {
    ...discard.previewRequest,
    selection: { scope: { kind: "hunk", pathRaw: "dHJhY2tlZC50eHQ=", side: "unstaged", index: 0, review: "hunk-key" }, deleteNewFiles: false },
  };
  const confirmation = { ...request, review: "hunk-discard-review" };
  const { hunkPreview, success } = discard;
  vi.mocked(invoke).mockResolvedValueOnce(hunkPreview);
  const preview = await client.worktreeDiscardPreview(request);
  expect(preview).toEqual({ ok: true, value: hunkPreview });
  expect(preview.ok && preview.value.steps[0]?.patch)
    .toContain("\n--- a/tracked.txt\n+++ b/tracked.txt\n@@ -1 +1 @@\n-base\n+dirty\n");

  vi.mocked(invoke).mockResolvedValueOnce(success);
  const result = await client.worktreeDiscard(confirmation, vi.fn());
  expect(result).toEqual({ ok: true, value: success });
  if (!result.ok) throw new Error("Missing successful discard result");
  expect(result.value).not.toHaveProperty("failure");

  const bad = { ok: false, error: { code: "internal_error", message: "Unexpected IPC failure" } };
  vi.mocked(invoke).mockResolvedValueOnce({ ...hunkPreview, steps: hunkPreview.steps.map((step) => ({ ...step, patch: null })) });
  expect(await client.worktreeDiscardPreview(request)).toEqual(bad);
  vi.mocked(invoke).mockResolvedValueOnce({ ...success, failure: null });
  expect(await client.worktreeDiscard(confirmation, vi.fn())).toEqual(bad);
});

it("rejects malformed worktree diff and staging responses", async () => {
  const request = actions.diffRequests[0] as Parameters<typeof client.worktreeDiff>[0];
  const [diff] = actions.diffs;
  if (!diff) throw new Error("Missing worktree diff fixture");
  vi.mocked(invoke).mockResolvedValueOnce({
    ...diff, content: { ...diff.content, hunks: [{ oldStart: -1 }] },
  });
  const bad = { ok: false, error: { code: "internal_error", message: "Unexpected IPC failure" } };
  expect(await client.worktreeDiff(request)).toEqual(bad);

  const stage = actions.stageRequests[0] as Parameters<typeof client.worktreeStage>[0];
  vi.mocked(invoke).mockResolvedValueOnce({ ...status, groups: null });
  expect(await client.worktreeStage(stage, vi.fn())).toEqual(bad);
});

it("validates all command results and forwards Tauri's camelCase arguments", async () => {
  const repositoryId = repository.id;
  const worktreePathRaw = status.worktree.path.raw;
  const [opened, alreadyOpen] = openAnswers;
  vi.mocked(invoke)
    .mockResolvedValueOnce(opened)
    .mockResolvedValueOnce(alreadyOpen)
    .mockResolvedValueOnce(worktrees)
    .mockResolvedValueOnce(status)
    .mockResolvedValueOnce(null);

  expect(await client.openRepository(repository.root.display)).toEqual({ ok: true, value: opened });
  // Opening a repository that is already open answers its tab instead of a second handle.
  expect(await client.openRepository(repository.root.display)).toEqual({ ok: true, value: alreadyOpen });
  expect(await client.listWorktrees(repositoryId)).toEqual({ ok: true, value: worktrees });
  expect(await client.worktreeStatus(repositoryId, worktreePathRaw)).toEqual({ ok: true, value: status });
  expect(await client.closeRepository(repositoryId)).toEqual({ ok: true, value: undefined });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["open_repository", { path: repository.root.display }],
    ["open_repository", { path: repository.root.display }],
    ["list_worktrees", { repositoryId }],
    ["worktree_status", { repositoryId, worktreePathRaw }],
    ["close_repository", { repositoryId }],
  ]);
});

it("checks a location without opening it and validates the answer", async () => {
  const [ready, alreadyOpen] = locationChecks;
  const error = { code: "invalid_path", message: "Expected an absolute Unix, drive, or UNC path" };
  vi.mocked(invoke)
    .mockResolvedValueOnce(ready)
    .mockResolvedValueOnce(alreadyOpen)
    .mockResolvedValueOnce({ state: "ready" })
    .mockRejectedValueOnce(error);
  expect(await client.checkLocation("/home/user/dev/evolgit")).toEqual({ ok: true, value: ready });
  expect(await client.checkLocation("/home/user/dev/evolgit")).toEqual({ ok: true, value: alreadyOpen });
  expect(await client.checkLocation("/home/user/dev/evolgit")).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.checkLocation("relative/path")).toEqual({ ok: false, error });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["check_location", { path: "/home/user/dev/evolgit" }],
    ["check_location", { path: "/home/user/dev/evolgit" }],
    ["check_location", { path: "/home/user/dev/evolgit" }],
    ["check_location", { path: "relative/path" }],
  ]);
});

it("asks the check about a clone destination with the source URL, and Open without one", async () => {
  const [ready] = locationChecks;
  vi.mocked(invoke).mockResolvedValue(ready);
  const url = "https://git.example.test/owner/evolgit.git";
  // Open's call keeps exactly the arguments it always sent; only the Clone dialog names its source URL (T14).
  expect(await client.checkLocation("/home/user/dev/evolgit")).toEqual({ ok: true, value: ready });
  expect(await client.checkLocation("/home/user/dev/evolgit", url)).toEqual({ ok: true, value: ready });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["check_location", { path: "/home/user/dev/evolgit" }],
    ["check_location", { path: "/home/user/dev/evolgit", url }],
  ]);
});

it("returns a stable IPC error when Tauri rejects with one", async () => {
  const error = { code: "unknown_repository", message: "Repository is not open" };
  vi.mocked(invoke).mockRejectedValueOnce(error);
  expect(await client.closeRepository("closed")).toEqual({ ok: false, error });
});

it("reads the recent list without arguments and parses it", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(recents);
  expect(await client.recentRepositories()).toEqual({ ok: true, value: recents });
  expect(vi.mocked(invoke).mock.calls).toEqual([["recent_repositories", {}]]);
});

it("normalizes a recent list that does not parse to internal_error", async () => {
  vi.mocked(invoke).mockResolvedValueOnce({ recents: [] }).mockResolvedValueOnce([{}, ...recents]);
  for (const request of [client.recentRepositories(), client.recentRepositories()]) {
    expect(await request).toMatchObject({ ok: false, error: { code: "internal_error" } });
  }
});

it("normalizes malformed responses and rejections to internal_error", async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce([worktrees[0], {}])
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce(true)
    .mockRejectedValueOnce("transport error");
  for (const request of [
    client.openRepository("/repo"),
    client.listWorktrees("r1"),
    client.worktreeStatus("r1", "L2E="),
    client.closeRepository("r1"),
    client.openRepository("/repo"),
  ]) {
    expect(await request).toMatchObject({ ok: false, error: { code: "internal_error" } });
  }
});

it("opens only a single directory and preserves cancellation", async () => {
  vi.mocked(open).mockResolvedValueOnce("/repo").mockResolvedValueOnce(null);
  expect(await client.pickFolder()).toBe("/repo");
  expect(await client.pickFolder()).toBeNull();
  expect(vi.mocked(open).mock.calls).toEqual([
    [{ directory: true, multiple: false }],
    [{ directory: true, multiple: false }],
  ]);
});

it("rejects unexpected picker responses and normalizes plugin failures", async () => {
  vi.mocked(open).mockResolvedValueOnce(["/repo"]).mockRejectedValueOnce("dialog failed");
  await expect(client.pickFolder()).rejects.toMatchObject({ code: "internal_error" });
  await expect(client.pickFolder()).rejects.toMatchObject({ code: "internal_error" });
});

it("sends the environment commands with Tauri's camelCase arguments and validates the answers", async () => {
  const [plan] = enableEnvironment;
  vi.mocked(invoke)
    .mockResolvedValueOnce(environments)
    .mockResolvedValueOnce(environments)
    .mockResolvedValueOnce(plan)
    .mockResolvedValueOnce(plan)
    .mockResolvedValueOnce(null);
  expect(await client.listEnvironments(true)).toEqual({ ok: true, value: environments });
  expect(await client.rescanEnvironments(false)).toEqual({ ok: true, value: environments });
  expect(await client.enableEnvironment("Ubuntu-24.04")).toEqual({ ok: true, value: plan });
  expect(await client.enableEnvironment("Ubuntu-24.04", "token")).toEqual({ ok: true, value: plan });
  expect(await client.disableEnvironment("Debian")).toEqual({ ok: true, value: undefined });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["list_environments", { includeToolOwned: true }],
    ["rescan_environments", { includeToolOwned: false }],
    ["enable_environment", { name: "Ubuntu-24.04" }],
    ["enable_environment", { name: "Ubuntu-24.04", confirmation: "token" }],
    ["disable_environment", { name: "Debian" }],
  ]);
});

it("sends install_agent with Tauri's camelCase arguments and validates the answer", async () => {
  const [plan, installed] = installAgent;
  vi.mocked(invoke).mockResolvedValueOnce(plan).mockResolvedValueOnce(installed).mockResolvedValueOnce({ outcome: "enabled" });
  expect(await client.installAgent("Ubuntu-24.04")).toEqual({ ok: true, value: plan });
  expect(await client.installAgent("Ubuntu-24.04", "token")).toEqual({ ok: true, value: installed });
  expect(await client.installAgent("Debian")).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["install_agent", { name: "Ubuntu-24.04" }],
    ["install_agent", { name: "Ubuntu-24.04", confirmation: "token" }],
    ["install_agent", { name: "Debian" }],
  ]);
});

it("normalizes malformed environment answers and keeps stable errors", async () => {
  const error = { code: "wsl_unavailable", message: "WSL launcher was not found: wsl.exe" };
  vi.mocked(invoke)
    .mockResolvedValueOnce([{}])
    .mockResolvedValueOnce({ outcome: "other" })
    .mockResolvedValueOnce(true)
    .mockRejectedValueOnce(error);
  expect(await client.listEnvironments(false)).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.enableEnvironment("Debian")).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.disableEnvironment("Debian")).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.rescanEnvironments(false)).toEqual({ ok: false, error });
});

const plan = commitPlans[1] as CommitPlanDto;

it("sends the commit editor's read commands with Tauri's camelCase arguments and validates the answers", async () => {
  const [context] = commitContexts;
  vi.mocked(invoke)
    .mockResolvedValueOnce(context)
    .mockResolvedValueOnce(commitPreview)
    .mockResolvedValueOnce(null);
  expect(await client.commitContext("r1", "L2E=")).toEqual({ ok: true, value: context });
  expect(await client.commitPreview("r1", "L2E=", plan)).toEqual({ ok: true, value: commitPreview });
  expect(await client.cancelCommit("op1")).toEqual({ ok: true, value: undefined });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["commit_context", { repositoryId: "r1", worktreePathRaw: "L2E=" }],
    ["commit_preview", { repositoryId: "r1", worktreePathRaw: "L2E=", plan }],
    ["cancel_commit", { operationId: "op1" }],
  ]);
});

it("starts a commit with a channel and hands its events over, parsed and in order", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(commitStarted);
  const received: unknown[] = [];
  const started = await client.commit("r1", "L2E=", plan, "token", (event) => received.push(event));
  expect(started).toEqual({ ok: true, value: commitStarted });
  const [call] = vi.mocked(invoke).mock.calls;
  expect(call?.[0]).toBe("commit");
  expect(call?.[1]).toEqual({
    repositoryId: "r1", worktreePathRaw: "L2E=", plan, snapshotToken: "token", onEvent: channels[0],
  });
  expect(channels).toHaveLength(1);
  await afterAnswer();
  // The fixture lists every kind of final; the stream ends at the first.
  const firstFinal = commitEvents.findIndex((event) => event.event === "finished");
  for (const event of commitEvents) channels[0]?.onmessage(event);
  expect(received).toEqual(commitEvents.slice(0, firstFinal + 1));
});

it("turns an event it cannot read into an internal_error final, so a commit never hangs", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(commitStarted);
  const received: unknown[] = [];
  await client.commit("r1", "L2E=", plan, "token", (event) => received.push(event));
  await afterAnswer();
  channels[0]?.onmessage({ event: "output", seq: "0", stream: "stdout", text: "x" });
  expect(received).toEqual([{
    event: "finished",
    result: { outcome: "error", code: "internal_error", message: "Unexpected IPC event" },
  }]);
});

// The client hands events over from a timer once the command has resolved.
const afterAnswer = () => new Promise<void>((done) => setTimeout(done, 0));
const finishedEvent = commitEvents.find((event) => event.event === "finished");
const outputEvent = commitEvents.find((event) => event.event === "output");

it("delivers at most one terminal event: a malformed one stands for it and everything after is ignored", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(commitStarted);
  const received: { event: string }[] = [];
  await client.commit("r1", "L2E=", plan, "token", (event) => received.push(event));
  await afterAnswer();
  channels[0]?.onmessage(outputEvent);
  channels[0]?.onmessage({ event: "finished", result: { outcome: "squashed" } });
  channels[0]?.onmessage(finishedEvent);
  channels[0]?.onmessage(outputEvent);
  expect(received.map((event) => event.event)).toEqual(["output", "finished"]);
  expect(received[1]).toMatchObject({ result: { outcome: "error", code: "internal_error" } });
});

it("lets an exception of the caller's callback through instead of turning it into a commit result", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(commitStarted);
  const seen: string[] = [];
  await client.commit("r1", "L2E=", plan, "token", (event) => {
    seen.push(event.event);
    throw new Error("caller bug");
  });
  await afterAnswer();
  expect(() => channels[0]?.onmessage(outputEvent)).toThrow("caller bug");
  // The throw produced no synthetic terminal, and the stream goes on.
  expect(seen).toEqual(["output"]);
  expect(() => channels[0]?.onmessage(finishedEvent)).toThrow("caller bug");
  expect(seen).toEqual(["output", "finished"]);
});

it("holds events that arrive before the command resolves, so the caller never sees one without the operation id", async () => {
  let resolve: (value: unknown) => void = () => undefined;
  vi.mocked(invoke).mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  const order: string[] = [];
  const pending = client.commit("r1", "L2E=", plan, "token", (event) => order.push(event.event));
  // A refusal found at once (stale snapshot, index lock) can reach the channel first.
  channels[0]?.onmessage(outputEvent);
  channels[0]?.onmessage(finishedEvent);
  expect(order).toEqual([]);
  resolve(commitStarted);
  const started = await pending.then((result) => { order.push("resolved"); return result; });
  expect(started).toEqual({ ok: true, value: commitStarted });
  // The caller has its answer first; the held events follow in order, once.
  expect(order).toEqual(["resolved"]);
  await afterAnswer();
  channels[0]?.onmessage(outputEvent);
  expect(order).toEqual(["resolved", "output", "finished"]);
});

it("drops the held events when the command itself was refused", async () => {
  vi.mocked(invoke).mockImplementationOnce(() => {
    channels[0]?.onmessage(outputEvent);
    return Promise.reject({ code: "commit_busy", message: "busy" });
  });
  const seen: string[] = [];
  const result = await client.commit("r1", "L2E=", plan, "token", (event) => seen.push(event.event));
  expect(result).toMatchObject({ ok: false, error: { code: "commit_busy" } });
  expect(seen).toEqual([]);
});

it("keeps delivering held events when the callback throws on one, so the terminal is never lost", async () => {
  vi.useFakeTimers();
  try {
    vi.mocked(invoke).mockImplementationOnce(() => {
      channels[0]?.onmessage(outputEvent);
      channels[0]?.onmessage(finishedEvent);
      return Promise.resolve(commitStarted);
    });
    const seen: string[] = [];
    await client.commit("r1", "L2E=", plan, "token", (event) => {
      seen.push(event.event);
      if (event.event === "output") throw new Error("caller bug");
    });
    // The error surfaces once the drain is done, and the finished event was delivered after it.
    expect(() => vi.advanceTimersByTime(0)).toThrow("caller bug");
    expect(seen).toEqual(["output", "finished"]);
    channels[0]?.onmessage(finishedEvent);
    expect(seen).toEqual(["output", "finished"]);
  } finally {
    vi.useRealTimers();
  }
});

it("keeps delivery closed after a failed start (refused or malformed), for late events too", async () => {
  vi.mocked(invoke).mockRejectedValueOnce({ code: "commit_busy", message: "busy" }).mockResolvedValueOnce({});
  const seen: string[] = [];
  for (const index of [0, 1]) {
    expect(await client.commit("r1", "L2E=", plan, "token", (event) => seen.push(event.event))).toMatchObject({ ok: false });
    await afterAnswer();
    channels[index]?.onmessage(outputEvent);
    channels[index]?.onmessage(finishedEvent);
  }
  expect(seen).toEqual([]);
});

it("keeps stable commit errors and normalizes malformed commit answers", async () => {
  const busy = { code: "commit_busy", message: "Another commit of this repository is still running" };
  vi.mocked(invoke)
    .mockRejectedValueOnce(busy)
    .mockResolvedValueOnce({ operationId: 1 })
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(true);
  expect(await client.commit("r1", "L2E=", plan, "token", () => undefined)).toEqual({ ok: false, error: busy });
  expect(await client.commit("r1", "L2E=", plan, "token", () => undefined))
    .toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.commitPreview("r1", "L2E=", plan)).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.cancelCommit("op1")).toMatchObject({ ok: false, error: { code: "internal_error" } });
});

const clonePlan = clonePlans[0];
if (!clonePlan) throw new Error("clone plan fixture is missing");
const cloneOutput = cloneEvents.find((event) => event.event === "output");
const cloneFinished = cloneEvents.find((event) => event.event === "finished");
const written = acceptHostKey.find((answer) => answer.outcome === "written");
const alreadyKnown = acceptHostKey.find((answer) => answer.outcome === "alreadyKnown");
if (!cloneOutput || !cloneFinished || !written || !alreadyKnown) throw new Error("clone fixtures are short");

it("sends the clone's commands with Tauri's camelCase arguments and validates the answers", async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce(cloneStarted)
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce(written)
    .mockResolvedValueOnce(alreadyKnown);
  expect(await client.clone(clonePlan, () => undefined)).toEqual({ ok: true, value: cloneStarted });
  expect(await client.cancelClone("op1")).toEqual({ ok: true, value: undefined });
  expect(await client.acceptHostKey({
    environment: { kind: "native" }, host: "git.example.invalid", port: 2222,
    keyType: "ssh-ed25519", fingerprintSha256: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
  })).toEqual({ ok: true, value: written });
  expect(await client.acceptHostKey({
    environment: { kind: "native" }, host: "git.example.invalid", port: 2222,
    keyType: "ssh-ed25519", fingerprintSha256: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
  })).toEqual({ ok: true, value: alreadyKnown });
  expect(vi.mocked(invoke).mock.calls[0]).toEqual(["clone", { plan: clonePlan, onEvent: channels[0] }]);
  expect(vi.mocked(invoke).mock.calls.slice(1)).toEqual([
    ["cancel_clone", { operationId: "op1" }],
    ["accept_host_key", {
      environment: { kind: "native" }, host: "git.example.invalid", port: 2222,
      keyType: "ssh-ed25519", fingerprintSha256: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
    }],
    ["accept_host_key", {
      environment: { kind: "native" }, host: "git.example.invalid", port: 2222,
      keyType: "ssh-ed25519", fingerprintSha256: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
    }],
  ]);
});

it("hands a clone's events over parsed and in order, the terminal one last", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(cloneStarted);
  const received: unknown[] = [];
  expect(await client.clone(clonePlan, (event) => received.push(event))).toEqual({ ok: true, value: cloneStarted });
  await afterAnswer();
  for (const event of cloneEvents) channels[0]?.onmessage(event);
  expect(received).toEqual(cloneEvents);
});

it("turns a clone event it cannot read into an internal_error final, so a clone never hangs", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(cloneStarted);
  const received: unknown[] = [];
  await client.clone(clonePlan, (event) => received.push(event));
  await afterAnswer();
  channels[0]?.onmessage({ event: "phase", phase: "counting", percent: "5" });
  expect(received).toEqual([{
    event: "finished",
    result: { outcome: "error", code: "internal_error", message: "Unexpected IPC event" },
  }]);
});

it("delivers at most one terminal event of a clone and ignores everything after it", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(cloneStarted);
  const received: { event: string }[] = [];
  await client.clone(clonePlan, (event) => received.push(event));
  await afterAnswer();
  channels[0]?.onmessage(cloneOutput);
  channels[0]?.onmessage({ event: "finished", result: { outcome: "squashed" } });
  channels[0]?.onmessage(cloneFinished);
  channels[0]?.onmessage(cloneOutput);
  expect(received.map((event) => event.event)).toEqual(["output", "finished"]);
  expect(received[1]).toMatchObject({ result: { outcome: "error", code: "internal_error" } });
});

it("holds a clone's events until the command resolves, so the caller never sees one without the id", async () => {
  let resolve: (value: unknown) => void = () => undefined;
  vi.mocked(invoke).mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  const order: string[] = [];
  const pending = client.clone(clonePlan, (event) => order.push(event.event));
  channels[0]?.onmessage(cloneOutput);
  channels[0]?.onmessage(cloneFinished);
  expect(order).toEqual([]);
  resolve(cloneStarted);
  const started = await pending.then((result) => { order.push("resolved"); return result; });
  expect(started).toEqual({ ok: true, value: cloneStarted });
  expect(order).toEqual(["resolved"]);
  await afterAnswer();
  expect(order).toEqual(["resolved", "output", "finished"]);
});

it("drops a clone's held events when the command itself was refused", async () => {
  vi.mocked(invoke).mockImplementationOnce(() => {
    channels[0]?.onmessage(cloneOutput);
    return Promise.reject({ code: "clone_busy", message: "busy" });
  });
  const seen: string[] = [];
  const result = await client.clone(clonePlan, (event) => seen.push(event.event));
  expect(result).toMatchObject({ ok: false, error: { code: "clone_busy" } });
  expect(seen).toEqual([]);
});

it("lets an exception of the caller's clone callback through and keeps the terminal", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(cloneStarted);
  const seen: string[] = [];
  await client.clone(clonePlan, (event) => {
    seen.push(event.event);
    throw new Error("caller bug");
  });
  await afterAnswer();
  expect(() => channels[0]?.onmessage(cloneOutput)).toThrow("caller bug");
  expect(seen).toEqual(["output"]);
  expect(() => channels[0]?.onmessage(cloneFinished)).toThrow("caller bug");
  expect(seen).toEqual(["output", "finished"]);
});

it("keeps stable clone errors and normalizes malformed clone answers", async () => {
  const busy = { code: "clone_busy", message: "Another clone into this destination is still running" };
  vi.mocked(invoke)
    .mockRejectedValueOnce(busy)
    .mockResolvedValueOnce({ operationId: 1 })
    .mockResolvedValueOnce({ outcome: "written" })
    .mockResolvedValueOnce(true);
  expect(await client.clone(clonePlan, () => undefined)).toEqual({ ok: false, error: busy });
  vi.mocked(invoke).mockResolvedValueOnce({});
  expect(await client.clone(clonePlan, () => undefined)).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.acceptHostKey({
    environment: { kind: "native" }, host: "git.example.invalid", port: 2222,
    keyType: "ssh-ed25519", fingerprintSha256: "SHA256:presented",
  })).toMatchObject({ ok: false, error: { code: "internal_error" } });
  expect(await client.cancelClone("op1")).toMatchObject({ ok: false, error: { code: "internal_error" } });
});
