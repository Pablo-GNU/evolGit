import { describe, expect, it } from "vitest";
import errors from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import linked from "../../../src-tauri/tests/fixtures/ipc/repository-linked.json";
import main from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import {
  parseIpcError,
  parseRepositoryDto,
  parseWorktreeDto,
  parseWorktreeStatusDto,
} from "./guards";
import { ipcErrorCodes } from "./types";

describe("Rust IPC fixtures", () => {
  it.each([main, linked])("accepts repository $id", (fixture) => {
    expect(parseRepositoryDto(fixture)).toEqual(fixture);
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
