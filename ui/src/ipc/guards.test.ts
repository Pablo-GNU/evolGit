import { describe, expect, it } from "vitest";
import enableEnvironment from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import environments from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import errors from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import linked from "../../../src-tauri/tests/fixtures/ipc/repository-linked.json";
import main from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import wsl from "../../../src-tauri/tests/fixtures/ipc/repository-wsl.json";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import {
  parseEnableEnvironmentDto,
  parseEnvironmentEntryDto,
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

  it("covers every agent status in the environment fixture", () => {
    const statuses = environments.map((entry) => entry.agent?.status);
    expect(new Set(statuses)).toEqual(
      new Set([undefined, "ready", "not_enabled", "install_needed", "starting", "failed"]),
    );
  });

  it.each(enableEnvironment)("accepts the $outcome answer of enable_environment", (fixture) => {
    expect(parseEnableEnvironmentDto(fixture)).toEqual(fixture);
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
