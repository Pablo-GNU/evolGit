import { describe, expect, it } from "vitest";
import errors from "../../../src-tauri/tests/fixtures/ipc/errors.json";
import { parseIpcError } from "../ipc/guards";
import { ipcErrorCodes, type IpcError } from "../ipc/types";
import { agentRepairFeedback, errorMessage, locationBanners, openErrorMessage, safeDirectoryCommand } from "./messages";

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
  for (const code of ["not_a_repository", "worktree_missing", "timeout", "unknown_repository", "bare_repository_has_no_work_tree", "invalid_path", "wsl_unavailable", "distro_not_found", "agent_not_installed", "agent_failed", "protocol_mismatch", "linux_path_on_windows", "tool_owned_distribution", "wsl_list_failed", "response_too_large", "identity_unset", "invalid_commit_plan", "stale_snapshot", "index_locked", "commit_busy", "wsl_commit_unavailable", "unknown_operation", "invalid_clone_plan", "clone_busy", "clone_in_distribution_unavailable", "clone_authentication_failed", "clone_network_unreachable", "clone_repository_not_found", "clone_destination_not_empty", "clone_failed", "clone_cancelled", "clone_host_key_unknown", "clone_host_key_changed", "clone_host_key_check_failed", "clone_host_key_fingerprint_mismatch", "clone_host_key_write_failed"] as const) {
    expect(errorMessage({ code, message: "m" }).hint, code).toBeTruthy();
  }
});

it("explains each WSL agent transport failure with its own title and next step", () => {
  const expected = {
    wsl_unavailable: ["WSL is not available", /install or enable wsl.*restart evolgit/i],
    distro_not_found: ["The WSL distribution was not found", /enable.*distribution|check.*name/i],
    agent_not_installed: ["The EvolGit agent is not installed", /install agent.*settings › ssh & environments.*open the repository again/i],
    agent_failed: ["The EvolGit agent stopped working", /open the repository again/i],
    protocol_mismatch: ["The EvolGit agent is out of date", /reinstall agent.*settings › ssh & environments.*open the repository again/i],
    tool_owned_distribution: ["This distribution belongs to another tool", /docker desktop.*rancher desktop.*own distribution/i],
    wsl_list_failed: ["WSL could not list your distributions", /wsl --list --verbose.*rescan/i],
    response_too_large: ["The result is too large to show", /too much data.*other repositories.*still/i],
  } as const;
  for (const [code, [title, hint]] of Object.entries(expected)) {
    const message = errorMessage(forCode(code as IpcError["code"]));
    expect(message.title).toBe(title);
    expect(message.hint, code).toMatch(hint);
    expect(message.detail, code).toBe(forCode(code as IpcError["code"]).message);
  }
});

it("reports a failed reinstall without claiming the copy failed or the old session ended", () => {
  const message = "The EvolGit agent did not start (the agent that was already running stays in use)";
  expect(agentRepairFeedback("Debian", "Reinstall agent", { code: "agent_failed", message })).toEqual({
    notice: "Agent reinstall did not complete in Debian.",
    error: { title: "Could not reinstall the EvolGit agent", detail: message },
  });
  expect(agentRepairFeedback("Debian", "Reinstall agent")).toEqual({ notice: "Agent installed in Debian." });
});

it("keeps the existing feedback for a failed initial install", () => {
  const error = forCode("distro_not_found");
  expect(agentRepairFeedback("Debian", "Install agent", error)).toEqual({
    notice: "The agent was not installed in Debian.",
    error: errorMessage(error),
  });
});

it("explains each clone error with its own title and next step", () => {
  const expected = {
    invalid_clone_plan: ["The clone cannot be made as written", /check the source url.*folder name|nothing was run/i],
    clone_busy: ["A clone into this folder is already running", /wait.*stop|same destination/i],
    clone_in_distribution_unavailable: ["Enable this WSL distribution to clone into it", /enable the distribution.*try again/i],
    clone_authentication_failed: ["Git could not sign in to the source", /nothing was cloned.*credentials|credentials.*try again/i],
    clone_network_unreachable: ["The source could not be reached", /network.*try again.*nothing was cloned/i],
    clone_repository_not_found: ["The source has no such repository", /owner.*repository name|nothing was cloned/i],
    clone_destination_not_empty: ["The folder already has something in it", /never overwrites.*existing folder/i],
    clone_failed: ["The clone could not be made", /output says why.*left as it was/i],
    clone_cancelled: ["The clone was stopped", /removed.*destination is as it was|trying again is safe/i],
    clone_host_key_unknown: ["Git does not trust this host key", /fingerprint|confirmed this host's key/i],
    clone_host_key_changed: ["The host key changed", /never replaces it.*nothing was written/i],
    clone_host_key_check_failed: ["The host key could not be checked", /ssh and ssh-keyscan are installed and usable there.*nothing was cloned/i],
    clone_host_key_external_trust_required: ["Trust this host outside EvolGit", /configured ssh.*verify.*retry/i],
    clone_host_key_git_config_unreadable: ["Git’s SSH configuration could not be read", /check that git runs.*files are readable and valid.*accept the host key again/i],
    clone_host_key_review_stale: ["The host-key review is out of date", /retry the clone.*review.*again/i],
    clone_host_key_fingerprint_mismatch: ["The host key is not the one you saw", /differs from the fingerprint you accepted.*nothing was written/i],
    clone_host_key_write_failed: ["The host key could not be saved", /known_hosts.*permissions.*accept the key again/i],
  } as const;
  for (const [code, [title, hint]] of Object.entries(expected)) {
    const message = errorMessage(forCode(code as IpcError["code"]));
    expect(message.title).toBe(title);
    expect(message.hint, code).toMatch(hint);
    expect(message.detail, code).toBe(forCode(code as IpcError["code"]).message);
  }
});

it("explains each commit error with its own title and next step", () => {
  const expected = {
    identity_unset: ["Git does not know who you are", /user\.name.*user\.email|configure/i],
    invalid_commit_plan: ["The commit cannot be made as written", /fix.*commit|message.*co-author/i],
    stale_snapshot: ["The staged changes changed", /review.*again/i],
    index_locked: ["Another Git process is using this repository", /does not remove.*lock|wait.*retry/i],
    commit_busy: ["A commit is already running", /wait.*cancel/i],
    wsl_commit_unavailable: ["Enable this WSL distribution to commit here", /enable the distribution|windows git/i],
    unknown_operation: ["That commit is no longer running", /already finished|nothing to cancel/i],
  } as const;
  for (const [code, [title, hint]] of Object.entries(expected)) {
    const error = forCode(code as IpcError["code"]);
    const message = errorMessage(error);
    expect(message.title).toBe(title);
    expect(message.hint, code).toMatch(hint);
    // The core's own text stays as the detail, except that the commands to run get a line each.
    expect(message.detail.replaceAll("\n", " "), code).toBe(error.message);
  }
  expect(forCode("identity_unset").message).toContain("git config --global user.name");
});

it("words the Open flow's refusal of a distribution that is not enabled as the board does", () => {
  const error = forCode("wsl_commit_unavailable");
  const open = openErrorMessage(error, "\\\\wsl.localhost\\Debian\\home\\u\\repo");
  // The board's #open-validation says "<environment> is not enabled." and offers Enable in Settings.
  expect(open.title).toBe("WSL · Debian is not enabled.");
  expect(open.hint).toMatch(/enable the distribution in settings, under ssh & environments.*open the repository again/i);
  // The core's message is about committing; the Open flow says what its own refusal did.
  expect(open.detail).toBe("The path is in a WSL distribution that is not enabled for EvolGit, so nothing was opened.");
  expect(open.settings).toBe(true);
  // The same distribution under the \\wsl$ spelling, under doubled separators, and a path that names none at all.
  expect(openErrorMessage(error, "\\\\wsl$\\Ubuntu-24.04\\home\\u").title).toBe("WSL · Ubuntu-24.04 is not enabled.");
  expect(openErrorMessage(error, String.raw`\\wsl.localhost\\Debian\\home\\u`).title).toBe("WSL · Debian is not enabled.");
  expect(openErrorMessage(error).title).toBe("This WSL distribution is not enabled.");
  expect(openErrorMessage(error, "C:\\dev\\notes").title).toBe("This WSL distribution is not enabled.");
  // The commit path keeps its own text, byte for byte (PRESERVE).
  expect(errorMessage(error).title).toBe("Enable this WSL distribution to commit here");
  expect(errorMessage(error).detail).toBe(error.message);
});

it("gives the rest of the codes the same words in the Open flow as everywhere else", () => {
  for (const code of ipcErrorCodes.filter((name) => name !== "wsl_commit_unavailable")) {
    expect(openErrorMessage({ code, message: "m" }), code).toEqual(errorMessage({ code, message: "m" }));
  }
});

it("puts each git config command of identity_unset on its own line", () => {
  const detail = errorMessage(forCode("identity_unset")).detail.split("\n");
  expect(detail).toHaveLength(3);
  expect(detail[0]).toMatch(/for example:$/);
  expect(detail[1]).toBe('git config --global user.name "Your Name"');
  expect(detail[2]).toBe('git config --global user.email "you@example.com"');
  const onlyName = errorMessage({
    code: "identity_unset",
    message: 'Git has no user.name configured. Configure it there, for example: git config --global user.name "Your Name"',
  }).detail.split("\n");
  expect(onlyName).toEqual([
    "Git has no user.name configured. Configure it there, for example:",
    'git config --global user.name "Your Name"',
  ]);
  // A message without commands is left alone.
  expect(errorMessage({ code: "identity_unset", message: "odd" }).detail).toBe("odd");
});

it("tells the user how to write a Linux path on Windows, keeping the core message as detail", () => {
  const error = forCode("linux_path_on_windows");
  const message = errorMessage(error);
  expect(message.title).toBe("Linux paths need their WSL location");
  expect(message.hint).toContain("\\\\wsl.localhost\\<distribution>\\");
  expect(message.detail).toBe(error.message);
});

it("falls back safely for an unknown code", () => {
  const unknown = { code: "from_the_future", message: "boom" } as unknown as IpcError;
  expect(errorMessage(unknown)).toEqual({ title: "Something went wrong", detail: "boom" });
});

it("does not send the user to Refresh after the agent failed: a dead session only recovers by reopening (R4-001)", () => {
  const message = errorMessage(forCode("agent_failed"));
  expect(message.hint).not.toMatch(/refresh/i);
  expect(message.hint).toMatch(/open the repository again/i);
});

describe("location banners", () => {
  const native = { kind: "native" } as const;
  const unc = { code: "wsl_unc_path", distro: "Debian" } as const;

  it("words the slow-mount warning", () => {
    expect(locationBanners([{ code: "slow_windows_mount" }], native, [])).toEqual([
      { id: "slow_windows_mount", message: "This repository is on a Windows drive mounted in WSL. Git may be slow here." },
    ]);
    expect(locationBanners([], native, [])).toEqual([]);
  });

  it("offers an explicit Enable action for a distribution that is not enabled (D8 2)", () => {
    expect(locationBanners([unc], native, [])).toEqual([{
      id: "wsl_unc_path",
      message: "This repository is in the WSL distribution Debian, which is not enabled. EvolGit opens it with Windows Git over the network path, which is slow and can need a safe.directory exception.",
      enable: "Debian",
    }]);
    expect(locationBanners([unc], native, ["Ubuntu"])[0]?.enable).toBe("Debian");
  });

  it("says to reopen once the distribution has been enabled, without offering to enable it again", () => {
    const [banner] = locationBanners([unc], native, ["debian"]);
    expect(banner?.enable).toBeUndefined();
    expect(banner?.message).toBe("Debian is now enabled. Open this repository again to read it through its agent.");
  });

  it("shows no WSL note when the agent serves the repository (D8 3)", () => {
    expect(locationBanners([unc], { kind: "wsl", distro: "Debian" }, [])).toEqual([]);
  });
});
