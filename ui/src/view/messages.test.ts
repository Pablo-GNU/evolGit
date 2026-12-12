import { expect, it } from "vitest";
import errors from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import { parseIpcError } from "../ipc/guards";
import { ipcErrorCodes, type IpcError } from "../ipc/types";
import { errorMessage, locationBanners, safeDirectoryCommand } from "./messages";

const fixture = Array.from(errors, parseIpcError);
const forCode = (code: IpcError["code"]) => {
  const error = fixture.find((item) => item.code === code);
  if (!error) throw new Error(`missing fixture ${code}`);
  return error;
};

it("has a titled, non-empty message for every stable code in the wire fixture", () => {
  expect(fixture.map((error) => error.code)).toEqual([...ipcErrorCodes]);
  for (const error of fixture) {
    const message = errorMessage(error);
    expect(message.title.length, error.code).toBeGreaterThan(0);
    expect(message.detail.length, error.code).toBeGreaterThan(0);
  }
});

it("explains missing Git with an install-and-restart hint", () => {
  const message = errorMessage(forCode("git_missing"));
  expect(message.title).toBe("Git was not found");
  expect(message.hint).toMatch(/install git/i);
  expect(message.hint).toMatch(/restart/i);
});

it("reports required and found Git versions", () => {
  const message = errorMessage(forCode("git_too_old"));
  expect(message.detail).toBe("EvolGit needs Git 3.0.0 or newer; found git version 2.53.0.");
  expect(errorMessage({ code: "git_too_old", message: "odd" }).detail).toBe("odd");
});

it("offers the safe.directory command as copyable text with the path", () => {
  const message = errorMessage(forCode("dubious_ownership"), "/home/me/my repo");
  expect(message.command).toBe("git config --global --add safe.directory '/home/me/my repo'");
  expect(message.hint).toMatch(/does not run/i);
  expect(errorMessage(forCode("dubious_ownership")).command)
    .toBe("git config --global --add safe.directory '<path>'");
});

it("quotes the safe.directory path for the shell it will be pasted into", () => {
  expect(safeDirectoryCommand("/tmp/it's")).toBe("git config --global --add safe.directory '/tmp/it'\\''s'");
  expect(safeDirectoryCommand("C:\\Users\\Me\\repo one"))
    .toBe('git config --global --add safe.directory "C:/Users/Me/repo one"');
});

it("prefixes UNC paths with %(prefix)/ in single quotes, as Git itself instructs", () => {
  const prefix = "git config --global --add safe.directory ";
  expect(safeDirectoryCommand("\\\\wsl.localhost\\Debian\\home\\user\\dev\\sample-repo"))
    .toBe(`${prefix}'%(prefix)///wsl.localhost/Debian/home/user/dev/sample-repo'`);
  expect(safeDirectoryCommand("\\\\wsl$\\Debian\\home\\u\\repo")).toBe(`${prefix}'%(prefix)///wsl$/Debian/home/u/repo'`);
  expect(safeDirectoryCommand("\\\\server\\share\\repo")).toBe(`${prefix}'%(prefix)///server/share/repo'`);
  expect(safeDirectoryCommand("//wsl.localhost/Debian/x")).toBe(`${prefix}'%(prefix)///wsl.localhost/Debian/x'`);
  expect(safeDirectoryCommand("\\\\wsl.localhost\\Debian\\it's")).toBe(`${prefix}'%(prefix)///wsl.localhost/Debian/it''s'`);
});

it("gives distinct titles and actionable hints for the remaining codes", () => {
  const titles = new Set(ipcErrorCodes.map((code) => errorMessage({ code, message: "m" }).title));
  expect(titles.size).toBe(ipcErrorCodes.length);
  for (const code of ["not_a_repository", "worktree_missing", "timeout", "unknown_repository", "bare_repository_has_no_work_tree", "invalid_path"] as const) {
    expect(errorMessage({ code, message: "m" }).hint, code).toBeTruthy();
  }
});

it("falls back safely for an unknown code", () => {
  const unknown = { code: "from_the_future", message: "boom" } as unknown as IpcError;
  expect(errorMessage(unknown)).toEqual({ title: "Something went wrong", detail: "boom" });
});

it("words the WSL and slow-mount location warnings", () => {
  expect(locationBanners([{ code: "wsl_unc_path", distro: "Debian" }, { code: "slow_windows_mount" }])).toEqual([
    { id: "wsl_unc_path", message: "This repository is in a WSL distribution (Debian). EvolGit opens it with Windows Git for now; WSL support arrives later." },
    { id: "slow_windows_mount", message: "This repository is on a Windows drive mounted in WSL. Git may be slow here." },
  ]);
  expect(locationBanners([])).toEqual([]);
});
