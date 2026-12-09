import { describe, expect, it } from "vitest";
import enableEnvironment from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import environments from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import environmentsToolOwned from "../../../src-tauri/tests/fixtures/ipc/environments-tool-owned.json";
import environmentsChecked from "../../../src-tauri/tests/fixtures/ipc/environments-checked.json";
import environmentsWslProblem from "../../../src-tauri/tests/fixtures/ipc/environments-wsl-problem.json";
import environmentsWslUnavailable from "../../../src-tauri/tests/fixtures/ipc/environments-wsl-unavailable.json";
import errors from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import installAgent from "../../../src-tauri/tests/fixtures/ipc/install-agent.json";
import linked from "../../../src-tauri/tests/fixtures/ipc/repository-linked.json";
import main from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import wsl from "../../../src-tauri/tests/fixtures/ipc/repository-wsl.json";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import {
  parseEnableEnvironmentDto,
  parseEnvironmentEntryDto,
  parseInstallAgentDto,
  parseIpcError,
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
});
