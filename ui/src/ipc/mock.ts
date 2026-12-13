// Headless mock IPC (build:mock / dev:mock only). The typed repository path selects the scenario:
// /demo/main, /demo/clean, /demo/conflict, /demo/many, /demo/errors/<code>, C:\demo\main (Windows indicator),
// /demo/wsl (served by the Debian agent), /demo/wsl-unc (\\wsl.localhost\Ubuntu-24.04\..., Windows Git until
// that distribution is enabled in the environments view) and /demo/close/fail (close_repository refuses, T13).
// The commit editor has its own: /demo/commit/hook (a hook refuses),
// /demo/commit/identity (identity unset), /demo/commit/stale (the staged set changes under the editor once), /demo/commit/slow
// (a hook runs until Cancel), /demo/commit/published (the tip is on the upstream), /demo/commit/unborn (no commit yet),
// /demo/commit/signing (Git signs commits and the signature fails), /demo/commit/locked (the index lock is held for three
// attempts, then free), /demo/commit/hookedit (a hook edits the files of a reword), /demo/commit/capped and /demo/commit/cappedfail
// (output past the stream's cap, waiting for Cancel or ending in a refusal), /demo/commit/moved, /demo/commit/indexchanged and
// /demo/commit/stuck (a slow hook whose stop ends with HEAD moved, with the staged files changed, or with Git not fully stopped),
// /demo/commit/unchecked (a reword whose tree cannot be checked), /demo/commit/busy (another commit of the repository is running),
// /demo/commit/nopreview (the command preview fails) and /demo/commit/many (40 staged files). Every other path commits with a few
// output events. /demo/errors/<code>, /demo/wsl and /demo/wsl-unc also reach the composer's states: no trigger, and no commit.
// The read-only check behind Open answers the same paths: `/demo/main` is ready, a folder below it is a
// subfolder, `/demo/worktree` is a linked worktree of `/demo/main`, `/demo/missing` (and a folder inside it) is not
// there, `/demo/errors/<code>` is not a repository, an enabled distribution's `\\wsl.localhost` path is
// served by its agent, and `/mnt/c` carries the slow-path note. `/demo/cloned` is a repository whose origin remote is
// `https://git.example.test/owner/cloned.git`, so the check of that URL into it answers `alreadyCloned` (T14).
// /demo/working-tree and /demo/working-tree-peer have independent indexes and a linked worktree each.
// Add -locked, -write-locked or -busy for Retry, -stale for stage drift, -lazy/-changing for one/repeated stale expansion, or -reopen for an edit after loading.
// `?host=linux` selects the Linux host, `?host=nowsl` a Windows without WSL,
// `?host=listfailed` a Windows whose WSL cannot be listed, `?host=nodistros` a Windows with WSL and no distribution.
import commitContextFixtures from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import errorFixtures from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import linkedFixture from "../../../src-tauri/tests/fixtures/ipc/repository-linked.json";
import recentFixtures from "../../../src-tauri/tests/fixtures/ipc/recent-repositories.json";
import repositoryFixture from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import wslFixture from "../../../src-tauri/tests/fixtures/ipc/repository-wsl.json";
import statusFixture from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktreeFixtures from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import type { IpcClient, IpcResult } from "./client";
import { cancelMockClone, mockAcceptHostKey, resetMockClone, startMockClone, type MockCloneTools } from "./mock-clone";
import { cancelMockCommit, newCommitState, startMockCommit, type CommitKind, type CommitState } from "./mock-commit";
import { createMockEnvironments, type MockEnvironments } from "./mock-environments";
import { createMockWorkingTree, mockWorkingTreeKind, type MockWorkingTree } from "./mock-working-tree";
import { parseCommitContextDto, parseIpcError, parseRecentRepositoryDto, parseRepositoryDto, parseWorktreeDto, parseWorktreeStatusDto } from "./guards";
import { conflictKinds, type CommitContextDto, type CommitPlanDto, type GroupsDto, type IpcError, type LocationCheckDto, type PathDto, type RepositoryDto, type WarningDto, type WorktreeDto, type WorktreeStatusDto } from "./types";

interface Scenario {
  repository: RepositoryDto;
  worktrees: WorktreeDto[];
  status: (worktree: WorktreeDto) => IpcResult<WorktreeStatusDto>;
  commit: CommitState;
  workingTrees?: Map<string, MockWorkingTree>;
  writing?: boolean;
  // The one demo scenario whose close_repository refuses, for the app's context report (T13).
  closeError?: IpcError;
}

const LATENCY_MS = 50;
const delay = () => new Promise<void>((resolve) => setTimeout(resolve, LATENCY_MS));
const ok = <T>(value: T): IpcResult<T> => ({ ok: true, value });
const fail = <T>(error: IpcError): IpcResult<T> => ({ ok: false, error });
const pathDto = (display: string): PathDto => ({
  display,
  raw: btoa(String.fromCharCode(...new TextEncoder().encode(display))),
});

function errorFor(code: string): IpcError {
  const errors = Array.from(errorFixtures, parseIpcError);
  return errors.find((error) => error.code === code) ?? errors.find((error) => error.code === "not_a_repository")
    ?? { code: "internal_error", message: "Mock fixture missing" };
}

const emptyGroups = (): GroupsDto => ({ staged: [], unstaged: [], untracked: [], conflicted: [] });

function withGroups(worktree: WorktreeDto, groups: GroupsDto, detached = worktree.detached): WorktreeStatusDto {
  const base = parseWorktreeStatusDto(statusFixture);
  const branch = detached ? { oid: base.branch.oid ?? "", head: { kind: "detached" as const } } : base.branch;
  return { branch, groups, worktree };
}

function mainStatus(worktree: WorktreeDto): IpcResult<WorktreeStatusDto> {
  if (worktree.kind === "bare") return fail(errorFor("bare_repository_has_no_work_tree"));
  if (!worktree.existsOnDisk) return fail(errorFor("worktree_missing"));
  const base = parseWorktreeStatusDto(statusFixture).groups;
  const groups: GroupsDto = {
    ...base,
    untracked: [
      ...base.untracked,
      { display: "caf�.txt", raw: "Y2Fm6S50eHQ=" },
      pathDto(`${"deeply/nested/".repeat(13)}long-file-name.txt`),
    ],
  };
  return ok(withGroups(worktree, groups));
}

function conflictStatus(worktree: WorktreeDto): IpcResult<WorktreeStatusDto> {
  const modified = (name: string, kind: "modified" | "deleted" | "typeChanged" | "added") => ({ path: pathDto(name), kind });
  return ok(withGroups(worktree, {
    staged: [modified("src/new module.ts", "added"), modified("README.md", "modified")],
    unstaged: [modified("src/app.ts", "modified"), modified("old.txt", "deleted"), modified("link", "typeChanged")],
    untracked: [pathDto("notes.txt")],
    conflicted: conflictKinds.map((kind) => ({ path: pathDto(`conflicts/${kind}.txt`), kind })),
  }));
}

// Forty staged files, so that the composer's staged list has to scroll inside the modal.
function stagedManyStatus(worktree: WorktreeDto): IpcResult<WorktreeStatusDto> {
  const staged = Array.from({ length: 40 }, (_, index) => ({ path: pathDto(`src/staged/file-${String(index).padStart(2, "0")}.ts`), kind: "added" as const }));
  return ok(withGroups(worktree, { ...emptyGroups(), staged }));
}

function manyStatus(worktree: WorktreeDto): IpcResult<WorktreeStatusDto> {
  const untracked = Array.from({ length: 10_000 }, (_, index) => pathDto(`generated/file-${String(index).padStart(5, "0")}.txt`));
  untracked.unshift(pathDto(`${"a-very-long-directory-name/".repeat(7)}file.txt`));
  return ok(withGroups(worktree, { ...emptyGroups(), untracked }));
}

// Created on first use: a module-level call would keep the mock in the production bundle.
let mockEnvironments: MockEnvironments | undefined;
function environments(): MockEnvironments {
  const host = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("host");
  mockEnvironments ??= createMockEnvironments(host === "linux" || host === "nowsl" || host === "listfailed" || host === "nodistros" ? host : "windows");
  return mockEnvironments;
}

// A path inside a WSL distribution: the agent serves it once the distribution is enabled, Windows Git otherwise (D8).
function wslScenario(distro: string, all: WorktreeDto[]): Scenario {
  const served = environments().isEnabled(distro);
  const raw = parseRepositoryDto(served ? wslFixture : linkedFixture);
  const root = served ? pathDto("/home/u/repo") : pathDto(`\\\\wsl.localhost\\${distro}\\home\\u\\repo`);
  const repository: RepositoryDto = {
    ...raw, root, commonDir: pathDto(`${root.display}/.git`),
    ...(served
      ? { environment: { kind: "wsl", distro } }
      : { location: { kind: "wslUnc", distro }, warnings: [{ code: "wsl_unc_path", distro }] }),
  };
  return { repository, worktrees: all.slice(0, 2), status: mainStatus, commit: newCommitState("ok") };
}

function scenario(typed: string): IpcResult<Scenario> {
  const path = typed.replace(/[\\/]+$/, "");
  if (!/^(\/|[A-Za-z]:|\\\\)/.test(path)) return fail(errorFor("invalid_path"));
  const errorCode = /^\/demo\/errors\/(.+)$/.exec(path)?.[1];
  if (errorCode) return fail(errorFor(errorCode));
  const all = Array.from(worktreeFixtures, parseWorktreeDto);
  const repository = (fixture: unknown): RepositoryDto => ({
    ...parseRepositoryDto(fixture), root: pathDto(path), commonDir: pathDto(`${path}/.git`),
  });
  const first = all.slice(0, 2);
  const unc = /^\\\\wsl(?:\.localhost|\$)\\([^\\]+)/i.exec(path)?.[1];
  if (unc) return ok(wslScenario(unc, all));
  const commitKind = /^\/demo\/commit\/(hook|identity|stale|slow|published|unborn|signing|locked|hookedit|capped|cappedfail|moved|indexchanged|stuck|unchecked|busy|nopreview)$/.exec(path)?.[1] as CommitKind | undefined;
  const served = (status: Scenario["status"], list: WorktreeDto[], kind: CommitKind = "ok", closeError?: IpcError): Scenario =>
    ({ repository: repository(repositoryFixture), worktrees: list, status, commit: newCommitState(kind), ...(closeError && { closeError }) });
  if (commitKind) return ok(served(mainStatus, all, commitKind));
  const treeKind = mockWorkingTreeKind(path);
  if (treeKind) {
    const workingTrees = new Map(first.map((tree) => [tree.path.raw, createMockWorkingTree(tree.path, treeKind, tree.kind === "linked", pathDto)]));
    const status: Scenario["status"] = (tree) => {
      const current = withGroups(tree, workingTrees.get(tree.path.raw)!.groups());
      if (tree.branch && !tree.detached) {
        const name = tree.branch.replace(/^refs\/heads\//, "");
        current.branch.head = { kind: "named", name };
        current.branch.upstream = `origin/${name}`;
      }
      return ok(current);
    };
    return ok({ ...served(status, first), workingTrees });
  }
  switch (path) {
    case "/demo/close/fail": return ok(served(mainStatus, first, "ok", errorFor("agent_failed")));
    case "C:\\demo\\main": return ok(served(mainStatus, all));
    case "/demo/main": return ok(served(mainStatus, all));
    case "/demo/clean": return ok(served((w) => ok(withGroups(w, emptyGroups())), first));
    // The clone the URL `https://git.example.test/owner/cloned.git` names, already on disk: the check of that URL into
    // this folder answers `alreadyCloned` and the button opens it (T14).
    case "/demo/cloned": return ok(served(mainStatus, first));
    case "/demo/conflict": return ok(served(conflictStatus, first));
    case "/demo/commit/many": return ok(served(stagedManyStatus, first));
    case "/demo/many": return ok(served(manyStatus, first.slice(0, 1)));
    case "/demo/wsl": return ok(wslScenario("Debian", all));
    case "/demo/wsl-unc": return ok(wslScenario("Ubuntu-24.04", all));
    default: return fail(errorFor("not_a_repository"));
  }
}

// What a commit and a change from outside did to the staged set: a commit empties it, and the stale scenario gains a file.
function currentStatus(found: Scenario, worktree: WorktreeDto): IpcResult<WorktreeStatusDto> {
  const status = found.status(worktree);
  if (!status.ok || worktree.kind === "bare" || found.workingTrees) return status;
  const { groups } = status.value;
  const staged = found.commit.committed ? [] : [...groups.staged, ...(found.commit.late ? [{ path: pathDto("late.txt"), kind: "added" as const }] : [])];
  return ok({ ...status.value, groups: { ...groups, staged } });
}

const open = new Map<string, Scenario>();
let counter = 0;

// Tests: forgets the open tabs and what a commit did to them, so that each test starts
// from the mock's own scenarios instead of another test's last open.
export function resetMockIpc(): void {
  open.clear();
  counter = 0;
  resetMockClone();
}

// A clone the mock finishes opens a tab of its own: the repository at the destination, with the
// fixture's worktrees moved to it, so the dialog's success can be followed to a real tab.
function clonedRepository(root: string): RepositoryDto {
  const repository: RepositoryDto = {
    ...parseRepositoryDto(repositoryFixture), id: `mock-${++counter}`, root: pathDto(root),
    commonDir: pathDto(`${root}/.git`),
  };
  const worktrees = Array.from(worktreeFixtures, parseWorktreeDto).slice(0, 2).map((worktree, index) =>
    index === 0 ? { ...worktree, path: pathDto(root) } : worktree);
  open.set(repository.id, { repository, worktrees, status: mainStatus, commit: newCommitState("ok") });
  return repository;
}

// What the mock's clone scenarios need from this file: its paths, its pinned errors and its registry.
const cloneTools: MockCloneTools = { path: pathDto, errorFor, openCloned: clonedRepository };

// The identity of one repository: the environment plus the common Git directory (D2).
function sameRepository(one: RepositoryDto, other: RepositoryDto): boolean {
  const sameEnvironment = one.environment.kind === "native"
    ? other.environment.kind === "native"
    : other.environment.kind === "wsl" &&
      one.environment.distro.toLowerCase() === other.environment.distro.toLowerCase();
  return sameEnvironment && one.commonDir.raw === other.commonDir.raw;
}

function lookup<T>(id: string, use: (scenario: Scenario) => IpcResult<T>): IpcResult<T> {
  const found = open.get(id);
  return found ? use(found) : fail(errorFor("unknown_repository"));
}

// The Linux path behind a `\\wsl.localhost\\<distro>\\...` path of an enabled distribution.
function uncPath(path: string): { distro: string; linux: string } | undefined {
  const match = /^\\\\wsl(?:\.localhost|\$)\\([^\\]+)(?:\\(.*))?$/i.exec(path);
  const distro = match?.[1];
  return distro ? { distro, linux: `/${(match?.[2] ?? "").replaceAll("\\", "/")}` } : undefined;
}

// The open tab a folder resolves to: the root itself or a folder inside it, split by the root's own separator.
// One repository is one handle (D2), so check_location and Open both answer that tab for any of its folders.
function openTabOf(path: string): [string, Scenario] | undefined {
  return [...open.entries()].find(([, found]) => {
    const root = found.repository.root.display.replace(/[\\/]+$/, "");
    return path === root || path.startsWith(`${root}${root.includes("\\") ? "\\" : "/"}`);
  });
}

// The origin remote of the mock's folders that are already a clone of a URL (T14). The comparison mirrors the
// backend's rule: exact equality after trimming surrounding whitespace, every trailing slash and one trailing `.git`.
const cloneOrigins: Record<string, string> = {
  "/demo/cloned": "https://git.example.test/owner/cloned.git",
};

function trimmedCloneUrl(url: string): string {
  const trimmed = url.trim().replace(/\/+$/, "");
  return trimmed.endsWith(".git") ? trimmed.slice(0, -".git".length) : trimmed;
}

function sameCloneUrl(left: string, right: string): boolean {
  return trimmedCloneUrl(left) === trimmedCloneUrl(right);
}

// The read-only check behind Open (its own demo paths): every state the app can answer, and no repository
// registered, because it only reads what is open. `url` is the Clone dialog's source URL (T14): a destination that
// already holds that clone answers `alreadyCloned`, before any already-open answer.
function checkedLocation(typed: string, url?: string): IpcResult<LocationCheckDto> {
  const path = typed.trim().replace(/[\\/]+$/, "");
  const unc = uncPath(path);
  if (unc && !environments().isEnabled(unc.distro)) {
    return ok({ state: "distributionNotEnabled", environment: { kind: "wsl", distro: unc.distro } });
  }
  if (!unc && !/^(\/|[A-Za-z]:\\)/.test(path)) return fail(errorFor("invalid_path"));
  const folder = unc ? unc.linux : path;
  const warnings: WarningDto[] = /^\/mnt\/[a-z](?:\/|$)/i.test(folder) ? [{ code: "slow_windows_mount" }] : [];
  // A destination that already holds the clone of that URL wins over the already-open answer, as the native backend's
  // check does (T14): the button reads Open either way. A distribution is the documented gap, so only a host path
  // names an origin here.
  const origin = unc ? undefined : cloneOrigins[folder];
  if (url !== undefined && origin !== undefined && sameCloneUrl(origin, url)) {
    return ok({ state: "alreadyCloned", environment: { kind: "native" }, root: pathDto(folder), warnings });
  }
  // The tab the repository has: the mock's own id, which is what openRepository answered. A folder below a
  // root is the same repository, as the real check answers.
  const already = openTabOf(folder);
  if (already) {
    const [id, found] = already;
    return ok({
      state: "alreadyOpen", environment: found.repository.environment, root: found.repository.root,
      repositoryId: id, warnings,
    });
  }
  if (unc) return ok({ state: "ready", environment: { kind: "wsl", distro: unc.distro }, root: pathDto(folder), warnings });
  const environment = { kind: "native" as const };
  if (folder === "/demo/missing" || folder.startsWith("/demo/missing/")) return ok({ state: "missingFolder", environment, warnings });
  if (folder === "/demo/worktree") {
    return ok({
      state: "worktree", environment, root: pathDto(folder), worktreeRepositoryRoot: pathDto("/demo/main"), warnings,
    });
  }
  if (folder.startsWith("/demo/main/")) return ok({ state: "subfolder", environment, root: pathDto("/demo/main"), warnings });
  const found = scenario(folder);
  if (!found.ok) {
    return ok({
      state: "notARepository", environment, warnings,
      ...(url !== undefined && folder === "C:\\demo\\notempty" && { destinationNotEmpty: true }),
    });
  }
  return ok({ state: "ready", environment: found.value.repository.environment, root: found.value.repository.root, warnings });
}

// The arguments after the global options, in the order of the real plan (crates/evolgit-git/src/commit.rs: args).
function commitArguments(plan: CommitPlanDto): string {
  const flags: [boolean, string][] = [
    [plan.mode !== "new", "--amend"], [plan.mode === "reword", "--only"], [plan.resetAuthor, "--reset-author"], [plan.skipHooks, "--no-verify"],
    [plan.signOff, "-s"], [plan.signing === "sign", "-S"], [plan.signing === "noSign", "--no-gpg-sign"], [plan.allowEmpty, "--allow-empty"],
  ];
  return ["commit", "-F", "-", ...flags.filter(([on]) => on).map(([, flag]) => flag)].join(" ");
}

// The refusals the commit commands share: the WSL path that cannot commit, an unknown worktree, a plan Rust would refuse.
function commitRefusal(found: Scenario, worktreePathRaw: string, plan: CommitPlanDto): IpcResult<never> | undefined {
  const { environment, location } = found.repository;
  if (environment.kind === "native" && location.kind === "wslUnc") return fail(errorFor("wsl_commit_unavailable"));
  if (!found.worktrees.some((item) => item.path.raw === worktreePathRaw)) return fail(errorFor("path_outside_repository"));
  return plan.message.trim() === "" ? fail(errorFor("invalid_commit_plan")) : undefined;
}

export const mockIpcClient: IpcClient = {
  async openRepository(path) {
    await delay();
    // A distribution that is not enabled has no agent, and no host Git reads its files over the UNC path: the backend
    // refuses such a path before any read (199a061), so the mock refuses it too, with the same code.
    const unc = uncPath(path.trim().replace(/[\\/]+$/, ""));
    if (unc && !environments().isEnabled(unc.distro)) return fail(errorFor("wsl_commit_unavailable"));
    // A folder of an open repository is that repository, which the backend resolves before it compares identity: it
    // answers that tab even for a path no scenario names, such as a clone's destination.
    const known = openTabOf(unc ? unc.linux : path.trim().replace(/[\\/]+$/, ""));
    if (known) {
      const [id, found] = known;
      return ok({ ...found.repository, id, outcome: "alreadyOpen" });
    }
    const found = scenario(path);
    if (!found.ok) return found;
    // One repository is one handle (D2): an open of an open repository answers that tab as
    // it was opened, and registers nothing.
    const existing = [...open.entries()].find(([, known]) => sameRepository(known.repository, found.value.repository));
    if (existing) {
      const [id, known] = existing;
      return ok({ ...known.repository, id, outcome: "alreadyOpen" });
    }
    const id = `mock-${++counter}`;
    open.set(id, found.value);
    return ok({ ...found.value.repository, id, outcome: "opened" });
  },
  // A check opens nothing: the demo's open repositories are only read.
  async checkLocation(path, url) {
    await delay();
    return checkedLocation(path, url);
  },
  async listWorktrees(repositoryId) {
    await delay();
    return lookup(repositoryId, (found) => ok(found.worktrees));
  },
  async worktreeDiff(request) {
    await delay();
    return lookup(request.repositoryId, (found) => {
      if (!found.workingTrees) return fail({ code: "internal_error", message: "Working-tree diff is not available in the mock client" });
      return found.workingTrees.get(request.worktreePathRaw)?.diff(request) ?? fail(errorFor("path_outside_repository"));
    });
  },
  async worktreeStage(request, onEvent) {
    await delay();
    const found = open.get(request.repositoryId);
    if (!found) return fail(errorFor("unknown_repository"));
    if (!found.workingTrees) return fail({ code: "internal_error", message: "Staging is not available in the mock client" });
    const tree = found.workingTrees.get(request.worktreePathRaw);
    const worktree = found.worktrees.find((item) => item.path.raw === request.worktreePathRaw);
    if (!tree || !worktree) return fail(errorFor("path_outside_repository"));
    if (found.writing) return fail(errorFor("write_busy"));
    found.writing = true;
    try {
      const error = await tree.stage(request, onEvent);
      return error ? fail(error) : currentStatus(found, worktree);
    } finally {
      found.writing = false;
    }
  },
  async worktreeDiscardPreview(request) {
    return lookup(request.repositoryId, (found) => {
      if (!found.workingTrees) return fail({ code: "internal_error", message: "Discard preview is not available in the mock client" });
      const worktree = found.worktrees.find((item) => item.path.raw === request.worktreePathRaw);
      if (!worktree) return fail(errorFor("path_outside_repository"));
      // Availability evidence only: no executable plan is offered under D7.
      return ok({ worktree: worktree.path, steps: [], excludedNewFiles: [], review: "mock-unavailable-discard",
        recoveryUnavailableReason: errorFor("discard_unavailable").message });
    });
  },
  async worktreeDiscard() {
    // Browser checks watch this sentinel: merely receiving the refusal would not prove confirmation was never called.
    console.error("Mock working tree: unexpected Discard confirmation");
    return fail(errorFor("discard_unavailable"));
  },
  async worktreeStatus(repositoryId, worktreePathRaw) {
    await delay();
    return lookup(repositoryId, (found) => {
      const worktree = found.worktrees.find((item) => item.path.raw === worktreePathRaw);
      return worktree ? currentStatus(found, worktree) : fail(errorFor("path_outside_repository"));
    });
  },
  async closeRepository(repositoryId) {
    await delay();
    const found = open.get(repositoryId);
    if (!found) return fail(errorFor("unknown_repository"));
    // A refused close keeps the handle, as the backend's failure does: the tab stays (T13).
    if (found.closeError) return fail(found.closeError);
    open.delete(repositoryId);
    return ok(undefined);
  },
  // The pinned Recent list; the mock does not record opens of its own.
  async recentRepositories() {
    await delay();
    return ok(Array.from(recentFixtures, parseRecentRepositoryDto));
  },
  listEnvironments: (includeToolOwned) => environments().listEnvironments(includeToolOwned),
  rescanEnvironments: (includeToolOwned) => environments().rescanEnvironments(includeToolOwned),
  enableEnvironment: (name, confirmation) => environments().enableEnvironment(name, confirmation),
  installAgent: (name, confirmation) => environments().installAgent(name, confirmation),
  disableEnvironment: (name) => environments().disableEnvironment(name),
  // The editor's read side: the staged files of the worktree status; the rest is the shared fixture. A WSL path whose
  // distribution is not enabled is refused as the real command does.
  async commitContext(repositoryId, worktreePathRaw) {
    await delay();
    return lookup(repositoryId, (found) => {
      const { environment, location } = found.repository;
      if (environment.kind === "native" && location.kind === "wslUnc") return fail(errorFor("wsl_commit_unavailable"));
      const worktree = found.worktrees.find((item) => item.path.raw === worktreePathRaw);
      if (!worktree) return fail(errorFor("path_outside_repository"));
      const status = currentStatus(found, worktree);
      if (!status.ok) return status;
      const [base] = Array.from(commitContextFixtures, parseCommitContextDto);
      if (!base) return fail(errorFor("internal_error"));
      const files = status.value.groups.staged;
      const count = (kind: string) => files.filter((file) => file.kind === kind).length;
      const tree = found.workingTrees?.get(worktreePathRaw);
      const commit = tree?.commit ?? found.commit;
      const context: CommitContextDto = {
        branch: status.value.branch, identity: base.identity,
        snapshotToken: tree?.snapshot(repositoryId) ?? `${base.snapshotToken}-${++commit.token}`,
        ...(commit.tip && { tip: commit.tip }),
        signing: { ...base.signing, gpgsign: commit.gpgsign },
        staged: {
          files,
          counts: {
            total: files.length, added: count("added"), modified: count("modified"), deleted: count("deleted"),
            renamed: count("renamed"), copied: count("copied"), typeChanged: count("typeChanged"),
          },
        },
      };
      return ok(context);
    });
  },
  async commitPreview(repositoryId, worktreePathRaw, plan) {
    await delay();
    return lookup(repositoryId, (found) => {
      const refused = commitRefusal(found, worktreePathRaw, plan);
      if (!refused && found.commit.kind === "nopreview") return fail(errorFor("agent_failed"));
      return refused ?? ok({ command: `git -c color.ui=false --no-pager -C '${found.repository.root.display}' ${commitArguments(plan)}`, message: `${plan.message}\n` });
    });
  },
  async commit(repositoryId, worktreePathRaw, plan, snapshotToken, onEvent) {
    await delay();
    return lookup(repositoryId, (found) => {
      const refused = commitRefusal(found, worktreePathRaw, plan);
      if (refused) return refused;
      if (found.commit.kind === "busy") return fail(errorFor("commit_busy"));
      const [base] = Array.from(commitContextFixtures, parseCommitContextDto);
      const tree = found.workingTrees?.get(worktreePathRaw);
      if (snapshotToken !== (tree?.snapshot(repositoryId) ?? `${base?.snapshotToken}-${found.commit.token}`)) return fail(errorFor("stale_snapshot"));
      if (!tree) return ok({ operationId: startMockCommit(found.commit, plan, onEvent, errorFor) });
      if (found.writing) return fail(errorFor("write_busy"));
      found.writing = true;
      return ok({ operationId: startMockCommit(tree.commit, plan, (event) => {
        if (event.event === "finished") {
          found.writing = false;
          if (event.result.outcome === "committed" && plan.mode !== "reword") tree.committed();
        }
        onEvent(event);
      }, errorFor) });
    });
  },
  async cancelCommit(operationId) {
    await delay();
    return cancelMockCommit(operationId) ? ok(undefined) : fail(errorFor("unknown_operation"));
  },
  // The clone's scenarios are chosen by the source URL (see mock-clone.ts), and a finished clone
  // registers the tab it opened.
  async clone(plan, onEvent) {
    await delay();
    return ok(startMockClone(plan, cloneTools, onEvent));
  },
  async cancelClone(operationId) {
    await delay();
    return cancelMockClone(operationId) ? ok(undefined) : fail(errorFor("unknown_operation"));
  },
  async acceptHostKey(request) {
    await delay();
    return ok(mockAcceptHostKey(request, cloneTools));
  },
  async pickFolder() {
    await delay();
    return "/demo/main";
  },
};
