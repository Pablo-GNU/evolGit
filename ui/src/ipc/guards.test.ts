import { describe, expect, it } from "vitest";
import enableEnvironment from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import environments from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import environmentsToolOwned from "../../../src-tauri/tests/fixtures/ipc/environments-tool-owned.json";
import environmentsChecked from "../../../src-tauri/tests/fixtures/ipc/environments-checked.json";
import environmentsWslProblem from "../../../src-tauri/tests/fixtures/ipc/environments-wsl-problem.json";
import commitContexts from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import commitEvents from "../../../src-tauri/tests/fixtures/ipc/commit-events.json";
import commitPreview from "../../../src-tauri/tests/fixtures/ipc/commit-preview.json";
import commitStarted from "../../../src-tauri/tests/fixtures/ipc/commit-started.json";
import acceptHostKey from "../../../src-tauri/tests/fixtures/ipc/accept-host-key.json";
import cloneEvents from "../../../src-tauri/tests/fixtures/ipc/clone-events.json";
import cloneOutcomes from "../../../src-tauri/tests/fixtures/ipc/clone-outcomes.json";
import clonePlans from "../../../src-tauri/tests/fixtures/ipc/clone-plan.json";
import cloneStarted from "../../../src-tauri/tests/fixtures/ipc/clone-started.json";
import hostKeyReports from "../../../src-tauri/tests/fixtures/ipc/host-key-report.json";
import environmentsWslUnavailable from "../../../src-tauri/tests/fixtures/ipc/environments-wsl-unavailable.json";
import errors from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import installAgent from "../../../src-tauri/tests/fixtures/ipc/install-agent.json";
import linked from "../../../src-tauri/tests/fixtures/ipc/repository-linked.json";
import locationChecks from "../../../src-tauri/tests/fixtures/ipc/location-check.json";
import main from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import openAnswers from "../../../src-tauri/tests/fixtures/ipc/open-repository.json";
import recents from "../../../src-tauri/tests/fixtures/ipc/recent-repositories.json";
import wsl from "../../../src-tauri/tests/fixtures/ipc/repository-wsl.json";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import {
  parseAcceptHostKeyDto,
  parseCloneEventDto,
  parseClonePlanDto,
  parseCloneStartedDto,
  parseHostKeyReportDto,
  parseCommitContextDto,
  parseCommitEventDto,
  parseCommitPreviewDto,
  parseCommitStartedDto,
  parseEnableEnvironmentDto,
  parseEnvironmentEntryDto,
  parseInstallAgentDto,
  parseIpcError,
  parseLocationCheckDto,
  parseOpenRepositoryDto,
  parseRecentRepositoryDto,
  parseRecentRepositoryList,
  parseRepositoryDto,
  parseWorktreeDto,
  parseWorktreeStatusDto,
} from "./guards";
import { ipcErrorCodes } from "./types";

describe("Rust IPC fixtures", () => {
  it.each([main, linked, wsl])("accepts repository $id", (fixture) => {
    expect(parseRepositoryDto(fixture)).toEqual(fixture);
  });

  it("tells the environment that served a repository", () => {
    expect(parseRepositoryDto(main).environment).toEqual({ kind: "native" });
    expect(parseRepositoryDto(wsl).environment).toEqual({ kind: "wsl", distro: "Debian" });
  });

  it.each(openAnswers)("accepts the $outcome answer of open_repository", (fixture) => {
    expect(parseOpenRepositoryDto(fixture)).toEqual(fixture);
  });

  it("answers an open with the repository and whether the call registered it", () => {
    const [opened, alreadyOpen] = openAnswers;
    if (!opened || !alreadyOpen) throw new Error("the fixture is short");
    expect(opened.outcome).toBe("opened");
    // The open that found the tab registers nothing, and answers that tab as it was opened.
    expect(alreadyOpen.outcome).toBe("alreadyOpen");
    expect(alreadyOpen.id).toBe(opened.id);
    expect(alreadyOpen.root).toEqual(opened.root);
    expect(alreadyOpen.commonDir).toEqual(opened.commonDir);
    // Everything a repository has, and nothing else: the answer is the repository plus the outcome.
    expect(Object.keys(parseOpenRepositoryDto(opened)).sort()).toEqual([...Object.keys(main), "outcome"].sort());
  });

  it.each(locationChecks)("accepts location check $state", (fixture) => {
    expect(parseLocationCheckDto(fixture)).toEqual(fixture);
  });

  it("covers every location check state and carries the data of each one", () => {
    const baseChecks = locationChecks.filter((entry) => !entry.worktreeRepositoryRoot && !entry.destinationNotEmpty);
    const byState = Object.fromEntries(baseChecks.map((entry) => [entry.state, entry]));
    expect(new Set(locationChecks.map((entry) => entry.state))).toEqual(new Set([
      "ready", "alreadyOpen", "worktree", "subfolder", "alreadyCloned", "notARepository", "missingFolder",
      "distributionNotEnabled",
    ]));
    expect(byState.ready).toMatchObject({
      environment: { kind: "native" }, root: { display: "/home/user/dev/evolgit" },
    });
    // A repository that is already open names its tab and the same root.
    expect(byState.alreadyOpen).toMatchObject({ repositoryId: "r1", root: byState.ready?.root });
    // A linked worktree is its own root, served by the distribution's agent.
    expect(byState.worktree).toMatchObject({
      environment: { kind: "wsl", distro: "Debian" }, root: { display: "/home/u/repo/topic" },
    });
    expect(byState.subfolder?.root).not.toEqual(byState.worktree?.root);
    // A clone destination that already holds that clone names the root it holds, and never a tab (T14).
    expect(byState.alreadyCloned).toMatchObject({ root: byState.ready?.root });
    expect(byState.alreadyCloned).not.toHaveProperty("repositoryId");
    // The states without a repository have no root and no tab.
    for (const state of ["notARepository", "missingFolder", "distributionNotEnabled"] as const) {
      expect(byState[state]).not.toHaveProperty("root");
      expect(byState[state]).not.toHaveProperty("repositoryId");
    }
    // The slow /mnt/c path comes with the state, not instead of it.
    expect(byState.missingFolder?.warnings).toEqual([{ code: "slow_windows_mount" }]);
    expect(byState.distributionNotEnabled?.environment).toEqual({ kind: "wsl", distro: "Ubuntu-24.04" });
  });

  it("rejects occupancy and owning-root fields of the wrong type or on the wrong state", () => {
    const linked = locationChecks.find((entry) => entry.worktreeRepositoryRoot !== undefined)!;
    const occupied = locationChecks.find((entry) => entry.destinationNotEmpty !== undefined)!;
    for (const invalid of [
      { ...linked, state: "ready" },
      { ...linked, worktreeRepositoryRoot: "repo" },
      { ...occupied, state: "missingFolder" },
      { ...occupied, destinationNotEmpty: "true" },
    ]) {
      expect(() => parseLocationCheckDto(invalid)).toThrow("Invalid IPC payload: LocationCheckDto");
    }
  });

  it.each(environments)("accepts environment $name", (fixture) => {
    expect(parseEnvironmentEntryDto(fixture)).toEqual(fixture);
  });

  it.each(environmentsToolOwned)("accepts environment $name of the tool-owned listing", (fixture) => {
    expect(parseEnvironmentEntryDto(fixture)).toEqual(fixture);
  });

  it("pins the per-distribution Git, owner, agent version and hidden count in the fixtures", () => {
    const [windows, debian] = environments;
    expect(windows).toMatchObject({ toolOwned: false, hiddenToolOwned: 1 });
    expect(debian).toMatchObject({
      toolOwned: false,
      git: { version: "git version 2.47.3", supportsPathFormatAbsolute: true, supportsWorktreeListZ: true },
      agentVersion: "0.0.0",
      agentUpdateAvailable: false,
    });
    const byName = Object.fromEntries(environmentsToolOwned.map((entry) => [entry.name, entry]));
    expect(byName["Windows"]).toMatchObject({ hiddenToolOwned: 0 });
    expect(byName["docker-desktop"]).toMatchObject({ toolOwned: true, owner: "Docker Desktop", enabled: false });
    expect(byName["Alpine"]).toMatchObject({ agentVersion: "0.0.0-older", agentUpdateAvailable: true });
    // Disabled: the version this app installed is known, the Git of a stopped agent is not.
    expect(byName["Ubuntu-24.04"]).toMatchObject({ agentVersion: "0.0.0", agentUpdateAvailable: false });
    expect(byName["Ubuntu-24.04"]).not.toHaveProperty("git");
    expect(environments.slice(2).every((entry) => !("git" in entry) && !("agentVersion" in entry))).toBe(true);
  });

  it("covers every agent status in the environment fixtures", () => {
    const statuses = [...environments, ...environmentsChecked].map((entry) => entry.agent?.status);
    expect(new Set(statuses)).toEqual(
      new Set([undefined, "ready", "not_enabled", "not_checked", "install_needed", "starting", "failed"]),
    );
  });

  it.each([...environmentsWslProblem, ...environmentsWslUnavailable])("accepts $name of a listing where WSL could not be listed", (fixture) => {
    expect(parseEnvironmentEntryDto(fixture)).toEqual(fixture);
  });

  it("carries the WSL problem on the host entry only as a stable code and a message", () => {
    const host = environmentsWslProblem.find((entry) => entry.name === "Windows");
    if (!host) throw new Error("the fixture has no host entry");
    expect(host.wslProblem).toMatchObject({ code: "wsl_list_failed", message: expect.stringContaining("wsl.exe --list --verbose") });
    expect(environmentsWslUnavailable[0]?.wslProblem).toMatchObject({ code: "wsl_unavailable" });
    expect(() => parseEnvironmentEntryDto({ ...host, wslProblem: { code: "internal_error", message: "x" } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...host, wslProblem: { code: "wsl_list_failed" } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...host, wslProblem: { code: "wsl_list_failed", message: "x", extra: 1 } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...host, wslProblem: "wsl_list_failed" })).toThrow();
  });

  it("accepts the WSL problem only on the Windows host entry", () => {
    const host = environmentsWslProblem.find((entry) => entry.name === "Windows");
    const debian = environmentsWslProblem.find((entry) => entry.name === "Debian");
    if (!host || !debian) throw new Error("the fixture lacks the host or the distribution");
    expect(() => parseEnvironmentEntryDto({ ...debian, wslProblem: host.wslProblem })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...host, name: "Linux" })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...host, kind: "wsl" })).toThrow();
  });

  it.each(environmentsChecked)("accepts checked environment $name", (fixture) => {
    expect(parseEnvironmentEntryDto(fixture)).toEqual(fixture);
  });

  it.each(enableEnvironment)("accepts the $outcome answer of enable_environment", (fixture) => {
    expect(parseEnableEnvironmentDto(fixture)).toEqual(fixture);
  });

  it.each(installAgent)("accepts the $outcome answer of install_agent", (fixture) => {
    expect(parseInstallAgentDto(fixture)).toEqual(fixture);
  });

  it("keeps install_agent and enable_environment answers apart", () => {
    const [plan, installed] = installAgent;
    expect(() => parseEnableEnvironmentDto(installed)).toThrow(TypeError);
    expect(() => parseInstallAgentDto({ ...plan, outcome: "enabled" })).toThrow(TypeError);
    expect(() => parseInstallAgentDto({ ...plan, confirmation: 1 })).toThrow(TypeError);
  });

  it.each(worktrees)("accepts worktree $path.display", (fixture) => {
    expect(parseWorktreeDto(fixture)).toEqual(fixture);
  });

  it("accepts status with all four change groups", () => {
    expect(parseWorktreeStatusDto(status)).toEqual(status);
  });

  it.each(errors)("accepts error $code", (fixture) => {
    expect(parseIpcError(fixture)).toEqual(fixture);
  });

  it("defines exactly the fixture's stable error codes", () => {
    expect(new Set(ipcErrorCodes)).toEqual(new Set(errors.map(({ code }) => code)));
  });

  it.each(recents)("accepts recent repository $name", (fixture) => {
    expect(parseRecentRepositoryDto(fixture)).toEqual(fixture);
  });

  it("pins the recent list's ten entries, most recent first, holding no credentials and no content", () => {
    // The fixture is the whole answer of recent_repositories: a name, an environment, a path and a time.
    expect(parseRecentRepositoryList(recents)).toEqual(recents);
    expect(Object.keys(parseRecentRepositoryDto(recents[0])).sort()).toEqual([
      "environment", "lastOpenedAt", "name", "path",
    ]);
    const times = parseRecentRepositoryList(recents).map((entry) => entry.lastOpenedAt);
    expect(times).toEqual([...times].sort((a, b) => b - a));
    expect(times.length).toBeLessThanOrEqual(10);
    expect(recents.map((entry) => entry.environment.kind === "wsl")).toContain(true);
  });
});

describe("malformed IPC payloads", () => {
  it("rejects missing repository fields, unknown fields, and malformed nested data", () => {
    const { id: _id, ...withoutId } = main;
    expect(() => parseRepositoryDto(withoutId)).toThrow();
    expect(() => parseRepositoryDto({ ...main, extra: true })).toThrow();
    expect(() => parseRepositoryDto({ ...main, root: { display: "/", raw: 1 } })).toThrow();
    expect(() => parseRepositoryDto({ ...linked, location: { kind: "wslUnc" } })).toThrow();
    expect(() => parseRepositoryDto({
      ...main, warnings: [{ code: "slow_windows_mount", distro: "Debian" }],
    })).toThrow();
  });

  it("rejects open answers without a known outcome or a whole repository", () => {
    const [opened] = openAnswers;
    if (!opened) throw new Error("the fixture is short");
    expect(() => parseOpenRepositoryDto({ ...opened, outcome: "reopened" })).toThrow();
    expect(() => parseOpenRepositoryDto({ ...opened, extra: true })).toThrow();
    const { outcome: _outcome, ...withoutOutcome } = opened;
    expect(() => parseOpenRepositoryDto(withoutOutcome)).toThrow();
    const { root: _root, ...withoutRoot } = opened;
    expect(() => parseOpenRepositoryDto(withoutRoot)).toThrow();
    // Only the open answer carries the outcome; a repository read by itself does not.
    expect(() => parseRepositoryDto(opened)).toThrow();
  });

  it("rejects location checks whose state and data disagree", () => {
    const byState = Object.fromEntries(locationChecks.map((entry) => [entry.state, entry]));
    const ready = byState.ready;
    const alreadyOpen = byState.alreadyOpen;
    const notARepository = byState.notARepository;
    const disabled = byState.distributionNotEnabled;
    if (!ready || !alreadyOpen || !notARepository || !disabled) throw new Error("fixture is short");
    const { root: _root, ...withoutRoot } = ready;
    const { repositoryId: _repositoryId, ...withoutTab } = alreadyOpen;
    expect(() => parseLocationCheckDto(withoutRoot)).toThrow();
    expect(() => parseLocationCheckDto(withoutTab)).toThrow();
    expect(() => parseLocationCheckDto({ ...ready, state: "opened" })).toThrow();
    expect(() => parseLocationCheckDto({ ...ready, extra: true })).toThrow();
    expect(() => parseLocationCheckDto({ ...ready, root: { display: "/repo" } })).toThrow();
    // A state without a repository cannot carry one, and only alreadyOpen names a tab.
    expect(() => parseLocationCheckDto({ ...notARepository, root: ready.root })).toThrow();
    expect(() => parseLocationCheckDto({ ...notARepository, repositoryId: "r1" })).toThrow();
    expect(() => parseLocationCheckDto({ ...ready, repositoryId: "r1" })).toThrow();
    expect(() => parseLocationCheckDto({ ...alreadyOpen, root: undefined })).toThrow();
    // Already cloned is a repository it can open: it carries a root, and never a tab of its own.
    const alreadyCloned = byState.alreadyCloned;
    if (!alreadyCloned) throw new Error("fixture is short");
    expect(() => parseLocationCheckDto({ ...alreadyCloned, root: undefined })).toThrow();
    expect(() => parseLocationCheckDto({ ...alreadyCloned, repositoryId: "r1" })).toThrow();
    // A path of a distribution that is not enabled names it.
    expect(() => parseLocationCheckDto({ ...disabled, environment: { kind: "native" } })).toThrow();
    expect(() => parseLocationCheckDto({ ...ready, warnings: [{ code: "slow_windows_mount", distro: "Debian" }] })).toThrow();
  });

  it("rejects malformed environments and enable answers", () => {
    const { environment: _environment, ...withoutEnvironment } = wsl;
    expect(() => parseRepositoryDto(withoutEnvironment)).toThrow();
    expect(() => parseRepositoryDto({ ...wsl, environment: { kind: "wsl" } })).toThrow();
    expect(() => parseRepositoryDto({ ...main, environment: { kind: "native", distro: "Debian" } })).toThrow();
    expect(() => parseRepositoryDto({ ...main, environment: { kind: "windows" } })).toThrow();

    const [windows, debian, , , , failed] = environments;
    expect(() => parseEnvironmentEntryDto({ ...debian, state: "paused" })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, kind: "linux" })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, wslVersion: "2" })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, wslVersion: 256 })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, agent: { status: "unknown" } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, agent: { status: "ready", code: "x" } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...failed, agent: { status: "failed", code: "agent_failed" } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...windows, extra: true })).toThrow();
    const withoutToolOwned: Record<string, unknown> = { ...debian };
    delete withoutToolOwned.toolOwned;
    expect(() => parseEnvironmentEntryDto(withoutToolOwned)).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, toolOwned: "no" })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, owner: 5 })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, git: { version: "git version 2.47.3" } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, git: { version: 2, supportsPathFormatAbsolute: true, supportsWorktreeListZ: true } })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, agentVersion: 1 })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...debian, agentUpdateAvailable: "yes" })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...windows, hiddenToolOwned: -1 })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...windows, hiddenToolOwned: 1.5 })).toThrow();
    expect(() => parseEnvironmentEntryDto({ ...windows, hiddenToolOwned: "1" })).toThrow();
    const [plan, enabled] = enableEnvironment;
    expect(() => parseEnableEnvironmentDto({ ...plan, willStart: "yes" })).toThrow();
    expect(() => parseEnableEnvironmentDto({ ...plan, outcome: "enabled" })).toThrow();
    expect(() => parseEnableEnvironmentDto({ ...enabled, environment: {} })).toThrow();
    expect(() => parseEnableEnvironmentDto({ outcome: "other" })).toThrow();
  });

  it("rejects mistyped optional worktree fields and unknown kinds", () => {
    const fixture = worktrees[0];
    expect(() => parseWorktreeDto({ ...fixture, head: null })).toThrow();
    expect(() => parseWorktreeDto({ ...fixture, branch: undefined })).toThrow();
    expect(() => parseWorktreeDto({ ...fixture, locked: { reason: false } })).toThrow();
    expect(() => parseWorktreeDto({ ...fixture, kind: "other" })).toThrow();
  });

  it("rejects malformed or missing status fields at any depth", () => {
    expect(() => parseWorktreeStatusDto(null)).toThrow();
    expect(() => parseWorktreeStatusDto({
      ...status, groups: { ...status.groups, conflicted: [{ path: main.root, kind: 0 }] },
    })).toThrow();
    expect(() => parseWorktreeStatusDto({
      ...status, branch: { head: { kind: "named" } },
    })).toThrow();
    for (const ahead of [-1, 0.5, 2 ** 32, "1"]) {
      expect(() => parseWorktreeStatusDto({
        ...status, branch: { ...status.branch, aheadBehind: { ahead, behind: 0 } },
      })).toThrow();
    }
  });

  it("rejects unknown error codes and missing messages", () => {
    expect(() => parseIpcError({ ...errors[0], code: "not_stable" })).toThrow();
    expect(() => parseIpcError({ code: "internal_error" })).toThrow();
  });

  it("rejects recent entries with a missing field, a stray field or a malformed environment", () => {
    const entry = recents[0];
    if (!entry) throw new Error("the fixture has no recent entry");
    const { lastOpenedAt: _lastOpenedAt, ...withoutTime } = entry;
    expect(() => parseRecentRepositoryDto(withoutTime)).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, extra: "token" })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, name: 1 })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, path: { display: "/repo" } })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, environment: { kind: "docker" } })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, environment: { kind: "wsl" } })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, lastOpenedAt: -1 })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, lastOpenedAt: 1.5 })).toThrow();
    expect(() => parseRecentRepositoryDto({ ...entry, lastOpenedAt: "1765440600000" })).toThrow();
    expect(() => parseRecentRepositoryList({ recents: [] })).toThrow(TypeError);
    expect(() => parseRecentRepositoryList([entry, {}])).toThrow(TypeError);
  });
});

describe("commit editor IPC fixtures", () => {
  it.each(commitContexts)("accepts the context with token $snapshotToken", (fixture) => {
    expect(parseCommitContextDto(fixture)).toEqual(fixture);
  });

  it("covers a ready identity with a tip and an unset identity on an unborn branch", () => {
    const [ready, unborn] = commitContexts.map(parseCommitContextDto);
    expect(ready?.identity.status).toBe("ok");
    expect(ready?.tip).toMatchObject({ subject: "Add the parser", published: true });
    expect(ready?.signing.format).toEqual({ kind: "ssh" });
    expect(unborn?.identity).toMatchObject({ status: "unset", code: "identity_unset", missingName: true });
    expect(unborn?.tip).toBeUndefined();
    expect(unborn?.signing.format).toEqual({ kind: "other", value: "sm2" });
  });

  it("accepts the preview and the started answer", () => {
    expect(parseCommitPreviewDto(commitPreview)).toEqual(commitPreview);
    expect(parseCommitStartedDto(commitStarted)).toEqual(commitStarted);
  });

  it.each(commitEvents.map((event, index) => [index, event.event, event] as const))(
    "accepts event %i (%s)", (_index, _kind, fixture) => {
      expect(parseCommitEventDto(fixture)).toEqual(fixture);
    });

  it("reports what a cancel and a reword left behind and the visible lock wait", () => {
    const finals = commitEvents.flatMap((event) => "result" in event ? [event.result] : []);
    expect(finals.some((result) => result.outcome === "cancelled" && result.indexChanged === true)).toBe(true);
    expect(finals.some((result) => result.outcome === "committed" && result.treeCheckFailed)).toBe(true);
    expect(commitEvents.find((event) => event.event === "waitingForLock")).toMatchObject({ attempt: 1, max: 5 });
  });

  it("covers every way a commit can end", () => {
    const outcomes = commitEvents.flatMap((event) => "result" in event ? [event.result.outcome] : []);
    expect(new Set(outcomes)).toEqual(new Set([
      "committed", "failed", "cancelled", "cancelIncomplete", "rewordChangedTree", "error",
    ]));
    const codes = commitEvents.flatMap((event) =>
      "result" in event && event.result.outcome === "error" ? [event.result.code] : []);
    expect(codes).toEqual(["identity_unset", "index_locked", "stale_snapshot"]);
  });

  it("rejects malformed contexts, events and finals", () => {
    const [ready, unborn] = commitContexts;
    const output = commitEvents.find((event) => event.event === "output");
    const capped = commitEvents.find((event) => event.event === "outputCapped");
    const waiting = commitEvents.find((event) => event.event === "waitingForLock");
    const committed = commitEvents.find((event) => "result" in event && event.result.outcome === "committed");
    const failed = commitEvents.find((event) => "result" in event && event.result.outcome === "failed");
    if (!ready || !unborn || !output || !capped || !waiting || !committed || !failed || !("result" in failed)) {
      throw new Error("fixture is short");
    }
    expect(() => parseCommitEventDto({ ...waiting, attempt: -1 })).toThrow();
    expect(() => parseCommitEventDto({ ...waiting, path: 1 })).toThrow();
    expect(() => parseCommitEventDto({
      event: "finished", result: { outcome: "cancelled", head: { state: "unborn" }, indexChanged: "yes" },
    })).toThrow();
    expect(() => parseCommitContextDto({ ...ready, extra: 1 })).toThrow();
    expect(() => parseCommitContextDto({ ...ready, snapshotToken: 1 })).toThrow();
    expect(() => parseCommitContextDto({ ...ready, identity: { status: "ok", name: "A" } })).toThrow();
    expect(() => parseCommitContextDto({ ...unborn, identity: { ...unborn.identity, code: "git_failed" } })).toThrow();
    expect(() => parseCommitContextDto({ ...ready, signing: { ...ready.signing, format: { kind: "pgp" } } })).toThrow();
    expect(() => parseCommitContextDto({ ...ready, staged: { ...ready.staged, counts: { ...ready.staged.counts, total: -1 } } })).toThrow();
    expect(() => parseCommitEventDto({ ...output, stream: "stdin" })).toThrow();
    expect(() => parseCommitEventDto({ ...output, seq: -1 })).toThrow();
    expect(() => parseCommitEventDto({ ...capped, limitBytes: "40" })).toThrow();
    expect(() => parseCommitEventDto({ event: "finished" })).toThrow();
    expect(() => parseCommitEventDto({ ...committed, result: { outcome: "committed", head: { state: "commit" }, cancelIncomplete: false, treeCheckFailed: false } })).toThrow();
    expect(() => parseCommitEventDto({ ...failed, result: { ...failed.result, code: "1" } })).toThrow();
    expect(() => parseCommitEventDto({ ...committed, result: { outcome: "squashed" } })).toThrow();
    expect(() => parseCommitEventDto({
      event: "finished", result: { outcome: "error", code: "not_stable", message: "m" },
    })).toThrow();
    expect(() => parseCommitStartedDto({ operationId: 1 })).toThrow();
    expect(() => parseCommitPreviewDto({ command: "git" })).toThrow();
  });
});

describe("clone and host-key IPC fixtures", () => {
  it.each(clonePlans)("accepts the plan of $url", (fixture) => {
    expect(parseClonePlanDto(fixture)).toEqual(fixture);
  });

  it("accepts the started answer and the events of a running clone", () => {
    expect(parseCloneStartedDto(cloneStarted)).toEqual(cloneStarted);
    for (const event of cloneEvents) expect(parseCloneEventDto(event)).toEqual(event);
  });

  it("covers the phases, the capped output and exactly one terminal event", () => {
    const phases = cloneEvents.flatMap((event) => event.event === "phase" ? [event.phase] : []);
    expect(phases).toEqual(["counting", "receiving", "resolvingDeltas", "updatingFiles"]);
    expect(cloneEvents.find((event) => event.event === "outputCapped")).toMatchObject({ limitBytes: 72 });
    expect(cloneEvents.filter((event) => event.event === "finished")).toHaveLength(1);
    // A phase Git printed without counts carries none.
    expect(cloneEvents.find((event) => event.event === "phase" && event.phase === "resolvingDeltas"))
      .toEqual({ event: "phase", phase: "resolvingDeltas", percent: 0 });
  });

  it.each(cloneOutcomes.map((outcome, index) => [index, outcome.outcome, outcome] as const))(
    "accepts outcome %i (%s)", (_index, _kind, fixture) => {
      const event = { event: "finished", result: fixture };
      expect(parseCloneEventDto(event)).toEqual(event);
    });

  it("covers every way a clone can end, with the inputs a retry needs", () => {
    expect(new Set(cloneOutcomes.map((outcome) => outcome.outcome))).toEqual(new Set([
      "cloned", "hostKeyRequired", "hostKeyChanged", "failed", "cancelled", "cancelIncomplete", "error",
    ]));
    const cloned = cloneOutcomes.find((outcome) => outcome.outcome === "cloned");
    expect(cloned).toMatchObject({ repository: { id: "r4", kind: "normal" } });
    const failed = cloneOutcomes.find((outcome) => outcome.outcome === "failed");
    expect(failed).toMatchObject({
      code: "clone_authentication_failed", exitCode: 128, plan: { folder: "parser" }, disk: { state: "partial" },
    });
    const cancelled = cloneOutcomes.find((outcome) => outcome.outcome === "cancelled");
    expect(cancelled).toMatchObject({ plan: { url: "https://git.example.invalid/owner/parser.git" } });
    const changed = cloneOutcomes.find((outcome) => outcome.outcome === "hostKeyChanged");
    expect(changed).toMatchObject({ report: { state: "changed", port: 2222 } });
  });

  it.each(hostKeyReports.map((report, index) => [index, report.state, report] as const))(
    "accepts host-key report %i (%s)", (_index, _state, fixture) => {
      expect(parseHostKeyReportDto(fixture)).toEqual(fixture);
    });

  it("keeps the key material out of the report and names the file an acceptance writes", () => {
    const unknown = hostKeyReports[0];
    if (!unknown) throw new Error("fixture is short");
    expect(unknown.keys[0]).toEqual({
      keyType: "ssh-ed25519",
      fingerprintSha256: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
    });
    expect(unknown.knownHosts?.display).toBe("/home/user/.ssh/known_hosts");
    expect(unknown.environment).toEqual({ kind: "native" });
  });

  it.each(acceptHostKey.map((answer, index) => [index, answer.outcome, answer] as const))(
    "accepts the host-key answer %i (%s)", (_index, _kind, fixture) => {
      expect(parseAcceptHostKeyDto(fixture)).toEqual(fixture);
    });

  it("rejects malformed plans, events, outcomes and answers", () => {
    const plan = clonePlans[0];
    const output = cloneEvents.find((event) => event.event === "output");
    const phase = cloneEvents.find((event) => event.event === "phase");
    const cloned = cloneOutcomes.find((outcome) => outcome.outcome === "cloned");
    const failed = cloneOutcomes.find((outcome) => outcome.outcome === "failed");
    const written = acceptHostKey.find((answer) => answer.outcome === "written");
    const report = hostKeyReports[0];
    if (!plan || !output || !phase || !cloned || !failed || !written || !report) throw new Error("fixture is short");
    expect(() => parseClonePlanDto({ ...plan, extra: 1 })).toThrow();
    expect(() => parseClonePlanDto({ ...plan, folder: 1 })).toThrow();
    expect(() => parseCloneEventDto({ ...output, seq: -1 })).toThrow();
    expect(() => parseCloneEventDto({ ...output, stream: "stdin" })).toThrow();
    expect(() => parseCloneEventDto({ ...phase, percent: 300 })).toThrow();
    expect(() => parseCloneEventDto({ ...phase, done: "42" })).toThrow();
    expect(() => parseCloneEventDto({ event: "finished" })).toThrow();
    expect(() => parseCloneEventDto({ event: "finished", result: { outcome: "squashed" } })).toThrow();
    expect(() => parseCloneEventDto({ event: "finished", result: { ...failed, code: "clone_unknown_failure" } }))
      .toThrow();
    expect(() => parseCloneEventDto({ event: "finished", result: { ...failed, code: "1" } })).toThrow();
    expect(() => parseCloneEventDto({
      event: "finished", result: { outcome: "cancelled", plan, destination: { display: "/d", raw: "L2Q=" } },
    })).toThrow();
    expect(() => parseCloneEventDto({ event: "finished", result: { ...cloned, repository: { id: "r4" } } })).toThrow();
    expect(() => parseHostKeyReportDto({ ...report, port: 70000 })).toThrow();
    expect(() => parseHostKeyReportDto({ ...report, keys: [{ keyType: "ssh-ed25519" }] })).toThrow();
    expect(() => parseHostKeyReportDto({ ...report, extra: true })).toThrow();
    expect(() => parseAcceptHostKeyDto({ outcome: "written" })).toThrow();
    expect(() => parseAcceptHostKeyDto({ outcome: "refused", code: "not_stable", message: "m" })).toThrow();
    expect(() => parseCloneStartedDto({ operationId: "" })).not.toThrow();
    expect(() => parseCloneStartedDto({})).toThrow();
  });
});
