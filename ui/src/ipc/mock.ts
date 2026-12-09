// Headless mock IPC (build:mock / dev:mock only). The typed repository path selects the scenario:
// /demo/main, /demo/clean, /demo/conflict, /demo/many, /demo/errors/<code>, C:\demo\main (Windows indicator),
// /demo/wsl (served by the Debian agent) and /demo/wsl-unc (\\wsl.localhost\Ubuntu-24.04\..., Windows Git until
// that distribution is enabled in the environments view). `?host=linux` selects the Linux host, `?host=nowsl` a Windows without WSL,
// `?host=listfailed` a Windows whose WSL cannot be listed, `?host=nodistros` a Windows with WSL and no distribution.
import commitContextFixtures from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import errorFixtures from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import linkedFixture from "../../../src-tauri/tests/fixtures/ipc/repository-linked.json";
import repositoryFixture from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import wslFixture from "../../../src-tauri/tests/fixtures/ipc/repository-wsl.json";
import statusFixture from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktreeFixtures from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import type { IpcClient, IpcResult } from "./client";
import { createMockEnvironments, type MockEnvironments } from "./mock-environments";
import { parseCommitContextDto, parseIpcError, parseRepositoryDto, parseWorktreeDto, parseWorktreeStatusDto } from "./guards";
import { conflictKinds, type CommitContextDto, type GroupsDto, type IpcError, type PathDto, type RepositoryDto, type WorktreeDto, type WorktreeStatusDto } from "./types";

interface Scenario {
  repository: RepositoryDto;
  worktrees: WorktreeDto[];
  status: (worktree: WorktreeDto) => IpcResult<WorktreeStatusDto>;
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
  return { repository, worktrees: all.slice(0, 2), status: mainStatus };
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
  switch (path) {
    case "C:\\demo\\main": return ok({ repository: repository(repositoryFixture), worktrees: all, status: mainStatus });
    case "/demo/main": return ok({ repository: repository(repositoryFixture), worktrees: all, status: mainStatus });
    case "/demo/clean": return ok({ repository: repository(repositoryFixture), worktrees: first, status: (w) => ok(withGroups(w, emptyGroups())) });
    case "/demo/conflict": return ok({ repository: repository(repositoryFixture), worktrees: first, status: conflictStatus });
    case "/demo/many": return ok({ repository: repository(repositoryFixture), worktrees: first.slice(0, 1), status: manyStatus });
    case "/demo/wsl": return ok(wslScenario("Debian", all));
    case "/demo/wsl-unc": return ok(wslScenario("Ubuntu-24.04", all));
    default: return fail(errorFor("not_a_repository"));
  }
}

const open = new Map<string, Scenario>();
let counter = 0;

function lookup<T>(id: string, use: (scenario: Scenario) => IpcResult<T>): IpcResult<T> {
  const found = open.get(id);
  return found ? use(found) : fail(errorFor("unknown_repository"));
}

export const mockIpcClient: IpcClient = {
  async openRepository(path) {
    await delay();
    const found = scenario(path);
    if (!found.ok) return found;
    const id = `mock-${++counter}`;
    open.set(id, found.value);
    return ok({ ...found.value.repository, id });
  },
  async listWorktrees(repositoryId) {
    await delay();
    return lookup(repositoryId, (found) => ok(found.worktrees));
  },
  async worktreeStatus(repositoryId, worktreePathRaw) {
    await delay();
    return lookup(repositoryId, (found) => {
      const worktree = found.worktrees.find((item) => item.path.raw === worktreePathRaw);
      return worktree ? found.status(worktree) : fail(errorFor("path_outside_repository"));
    });
  },
  async closeRepository(repositoryId) {
    await delay();
    return open.delete(repositoryId) ? ok(undefined) : fail(errorFor("unknown_repository"));
  },
  listEnvironments: (includeToolOwned) => environments().listEnvironments(includeToolOwned),
  rescanEnvironments: (includeToolOwned) => environments().rescanEnvironments(includeToolOwned),
  enableEnvironment: (name, confirmation) => environments().enableEnvironment(name, confirmation),
  installAgent: (name, confirmation) => environments().installAgent(name, confirmation),
  disableEnvironment: (name) => environments().disableEnvironment(name),
  // The editor's read side: the staged files of the worktree status; the rest is the shared fixture. A WSL path whose
  // distribution is not enabled is refused as the real command does. The other commit calls have no scenarios yet.
  async commitContext(repositoryId, worktreePathRaw) {
    await delay();
    return lookup(repositoryId, (found) => {
      const { environment, location } = found.repository;
      if (environment.kind === "native" && location.kind === "wslUnc") return fail(errorFor("wsl_commit_unavailable"));
      const worktree = found.worktrees.find((item) => item.path.raw === worktreePathRaw);
      if (!worktree) return fail(errorFor("path_outside_repository"));
      const status = found.status(worktree);
      if (!status.ok) return status;
      const [base] = Array.from(commitContextFixtures, parseCommitContextDto);
      if (!base) return fail(errorFor("internal_error"));
      const files = status.value.groups.staged;
      const count = (kind: string) => files.filter((file) => file.kind === kind).length;
      const context: CommitContextDto = {
        ...base, branch: status.value.branch,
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
  async commitPreview() {
    await delay();
    return fail(errorFor("wsl_commit_unavailable"));
  },
  async commit() {
    await delay();
    return fail(errorFor("wsl_commit_unavailable"));
  },
  async cancelCommit() {
    await delay();
    return fail(errorFor("unknown_operation"));
  },
  async pickFolder() {
    await delay();
    return "/demo/main";
  },
};
