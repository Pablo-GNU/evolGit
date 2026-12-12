import { beforeEach, expect, it } from "vitest";
import { mockIpcClient as mock, resetMockIpc } from "./mock";

// Each test opens its own tabs: a repository keeps the tab of its first open.
beforeEach(resetMockIpc);

// The read-only check behind Open: the mock answers every state the app can answer, without opening anything.
it("answers the mock's location states without opening a repository", async () => {
  const ready = await mock.checkLocation("/demo/main");
  expect(ready).toMatchObject({
    ok: true, value: { state: "ready", environment: { kind: "native" }, root: { display: "/demo/main" } },
  });
  expect(ready.ok && ready.value.repositoryId).toBeUndefined();

  expect(await mock.checkLocation("/demo/main/src")).toMatchObject({
    ok: true, value: { state: "subfolder", root: { display: "/demo/main" } },
  });
  expect(await mock.checkLocation("/demo/worktree")).toMatchObject({
    ok: true,
    value: { state: "worktree", root: { display: "/demo/worktree" }, worktreeRepositoryRoot: { display: "/demo/main" } },
  });
  // A folder that is not there, and one inside a parent that is not there either: both are missing, as the real check
  // answers for a destination whose parent Git would have to create.
  expect(await mock.checkLocation("/demo/missing")).toMatchObject({ ok: true, value: { state: "missingFolder" } });
  expect(await mock.checkLocation("/demo/missing/clone-target")).toMatchObject({ ok: true, value: { state: "missingFolder" } });
  expect(await mock.checkLocation("/notes")).toMatchObject({ ok: true, value: { state: "notARepository" } });
  // Nothing was registered by any of those checks.
  expect(await mock.listWorktrees("mock-1")).toMatchObject({ ok: false, error: { code: "unknown_repository" } });
});

it("answers a Windows non-empty plain folder just as the native Clone preview does", async () => {
  const folder = "C:\\demo\\notempty";
  const answer = { state: "notARepository", environment: { kind: "native" }, warnings: [] };
  expect(await mock.checkLocation(folder)).toEqual({ ok: true, value: answer });
  expect(await mock.checkLocation(folder, "https://git.example.test/owner/repo.git")).toEqual({
    ok: true, value: { ...answer, destinationNotEmpty: true },
  });
  expect(await mock.listWorktrees("mock-1")).toMatchObject({ ok: false, error: { code: "unknown_repository" } });
});

it("keeps the slow path note beside the state", async () => {
  const checked = await mock.checkLocation("/mnt/c/Users/user/evolgit");
  expect(checked.ok && checked.value.warnings).toEqual([{ code: "slow_windows_mount" }]);
  expect(checked.ok && checked.value.environment).toEqual({ kind: "native" });
});

it("answers already open with the id of the tab that has the repository", async () => {
  const opened = await mock.openRepository("/demo/main");
  if (!opened.ok) throw new Error(opened.error.code);
  expect(opened.value.outcome).toBe("opened");
  // Opening it again is that tab, as it was opened, and registers nothing.
  const again = await mock.openRepository("/demo/main");
  expect(again).toMatchObject({
    ok: true, value: { outcome: "alreadyOpen", id: opened.value.id, root: opened.value.root },
  });
  expect(await mock.listWorktrees(opened.value.id)).toMatchObject({ ok: true });
  expect(await mock.checkLocation("/demo/main")).toMatchObject({
    ok: true, value: { state: "alreadyOpen", repositoryId: opened.value.id, root: opened.value.root },
  });
  // A folder inside it is the same repository.
  expect(await mock.checkLocation("/demo/main/src")).toMatchObject({
    ok: true, value: { state: "alreadyOpen", repositoryId: opened.value.id },
  });
});

it("serves a distribution's path with its agent, and answers a distribution that is not enabled", async () => {
  expect(await mock.checkLocation("\\\\wsl.localhost\\Debian\\home\\u\\repo")).toMatchObject({
    ok: true, value: { state: "ready", environment: { kind: "wsl", distro: "Debian" } },
  });
  expect(await mock.checkLocation("\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo")).toMatchObject({
    ok: true, value: { state: "distributionNotEnabled", environment: { kind: "wsl", distro: "Ubuntu-24.04" } },
  });
});

it("answers the tab of a repository a folder belongs to, as the backend resolves a subfolder", async () => {
  const main = await mock.openRepository("/demo/main");
  if (!main.ok) throw new Error(main.error.code);
  // A folder inside an open repository is that repository: Open answers its tab, as check_location already does,
  // and registers nothing, so a clone's destination reaches its tab too (D2).
  expect(await mock.openRepository("/demo/main/src")).toMatchObject({
    ok: true, value: { outcome: "alreadyOpen", id: main.value.id, root: main.value.root },
  });
  expect(await mock.listWorktrees("mock-2")).toMatchObject({ ok: false, error: { code: "unknown_repository" } });
  // The root's own separator decides what is a folder inside it.
  const windows = await mock.openRepository("C:\\demo\\main");
  if (!windows.ok) throw new Error(windows.error.code);
  expect(await mock.openRepository("C:\\demo\\main\\src")).toMatchObject({
    ok: true, value: { outcome: "alreadyOpen", id: windows.value.id, root: windows.value.root },
  });
});

it("keeps Open's path rules: a relative path is an error", async () => {
  expect(await mock.checkLocation("demo/main")).toMatchObject({ ok: false, error: { code: "invalid_path" } });
});

// Closing a tab (T13): the mock closes the handle it holds, and one demo scenario refuses so the app's context
// report can be exercised headlessly.
it("closes a tab's handle, and refuses the one scenario whose agent session ended", async () => {
  const closed = await mock.openRepository("/demo/main");
  if (!closed.ok) throw new Error(closed.error.code);
  expect(await mock.closeRepository(closed.value.id)).toEqual({ ok: true, value: undefined });
  // The handle is gone: the tab's reads answer unknown_repository, as after a real close.
  expect(await mock.listWorktrees(closed.value.id)).toMatchObject({ ok: false, error: { code: "unknown_repository" } });
  expect(await mock.closeRepository(closed.value.id)).toMatchObject({ ok: false, error: { code: "unknown_repository" } });

  const refused = await mock.openRepository("/demo/close/fail");
  if (!refused.ok) throw new Error(refused.error.code);
  expect(await mock.closeRepository(refused.value.id)).toMatchObject({ ok: false, error: { code: "agent_failed" } });
  // A refused close keeps the repository registered: its tab stays.
  expect(await mock.listWorktrees(refused.value.id)).toMatchObject({ ok: true });
});

it("refuses an Open of a distribution that is not enabled, as the backend does since 199a061", async () => {
  for (const typed of ["\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo", "\\\\wsl$\\Ubuntu-24.04\\home\\u\\repo"]) {
    expect(await mock.openRepository(typed), typed).toMatchObject({ ok: false, error: { code: "wsl_commit_unavailable" } });
  }
  // Nothing was registered by the refusal, and an enabled distribution still opens through its agent.
  expect(await mock.listWorktrees("mock-1")).toMatchObject({ ok: false, error: { code: "unknown_repository" } });
  expect(await mock.openRepository("\\\\wsl.localhost\\Debian\\home\\u\\repo")).toMatchObject({
    ok: true, value: { outcome: "opened", environment: { kind: "wsl", distro: "Debian" } },
  });
});

// A destination that already holds the clone of the URL the dialog carries (T14): "Already cloned here", and the
// button opens that clone. The comparison is the backend's rule, mirrored by the mock.
it("answers the clone a destination already holds when the URL names it", async () => {
  const url = "https://git.example.test/owner/cloned.git";
  expect(await mock.checkLocation("/demo/cloned", url)).toMatchObject({
    ok: true,
    value: { state: "alreadyCloned", environment: { kind: "native" }, root: { display: "/demo/cloned" } },
  });
  // A trailing slash and a missing `.git` name the same clone.
  expect(await mock.checkLocation("/demo/cloned/", "https://git.example.test/owner/cloned")).toMatchObject({
    ok: true, value: { state: "alreadyCloned" },
  });
  // Open's check carries no URL, and another URL is another clone: both leave the folder a plain repository.
  expect(await mock.checkLocation("/demo/cloned")).toMatchObject({ ok: true, value: { state: "ready" } });
  expect(await mock.checkLocation("/demo/cloned", "https://git.example.test/owner/other.git")).toMatchObject({
    ok: true, value: { state: "ready" },
  });
  // Once that clone is open, the URL still answers the clone it holds, while Open answers its tab.
  const opened = await mock.openRepository("/demo/cloned");
  if (!opened.ok) throw new Error(opened.error.code);
  expect(await mock.checkLocation("/demo/cloned", url)).toMatchObject({
    ok: true, value: { state: "alreadyCloned", root: opened.value.root },
  });
  expect(await mock.checkLocation("/demo/cloned")).toMatchObject({
    ok: true, value: { state: "alreadyOpen", repositoryId: opened.value.id },
  });
});
