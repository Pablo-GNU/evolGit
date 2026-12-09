import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { beforeEach, expect, it, vi } from "vitest";
import repository from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import commitContexts from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import commitEvents from "../../../src-tauri/tests/fixtures/ipc/commit-events.json";
import commitPlans from "../../../src-tauri/tests/fixtures/ipc/commit-plan.json";
import commitPreview from "../../../src-tauri/tests/fixtures/ipc/commit-preview.json";
import commitStarted from "../../../src-tauri/tests/fixtures/ipc/commit-started.json";
import environments from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import installAgent from "../../../src-tauri/tests/fixtures/ipc/install-agent.json";
import enableEnvironment from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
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

it("validates all command results and forwards Tauri's camelCase arguments", async () => {
  const repositoryId = repository.id;
  const worktreePathRaw = status.worktree.path.raw;
  vi.mocked(invoke)
    .mockResolvedValueOnce(repository)
    .mockResolvedValueOnce(worktrees)
    .mockResolvedValueOnce(status)
    .mockResolvedValueOnce(null);

  expect(await client.openRepository(repository.root.display)).toEqual({ ok: true, value: repository });
  expect(await client.listWorktrees(repositoryId)).toEqual({ ok: true, value: worktrees });
  expect(await client.worktreeStatus(repositoryId, worktreePathRaw)).toEqual({ ok: true, value: status });
  expect(await client.closeRepository(repositoryId)).toEqual({ ok: true, value: undefined });
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["open_repository", { path: repository.root.display }],
    ["list_worktrees", { repositoryId }],
    ["worktree_status", { repositoryId, worktreePathRaw }],
    ["close_repository", { repositoryId }],
  ]);
});

it("returns a stable IPC error when Tauri rejects with one", async () => {
  const error = { code: "unknown_repository", message: "Repository is not open" };
  vi.mocked(invoke).mockRejectedValueOnce(error);
  expect(await client.closeRepository("closed")).toEqual({ ok: false, error });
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
  for (const event of commitEvents) channels[0]?.onmessage(event);
  expect(received).toEqual(commitEvents);
});

it("turns an event it cannot read into an internal_error final, so a commit never hangs", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(commitStarted);
  const received: unknown[] = [];
  await client.commit("r1", "L2E=", plan, "token", (event) => received.push(event));
  channels[0]?.onmessage({ event: "output", seq: "0", stream: "stdout", text: "x" });
  expect(received).toEqual([{
    event: "finished",
    result: { outcome: "error", code: "internal_error", message: "Unexpected IPC event" },
  }]);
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
