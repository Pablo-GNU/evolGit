import { describe, expect, it, vi } from "vitest";
import enableFixtures from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import environmentFixtures from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import toolOwnedFixtures from "../../../src-tauri/tests/fixtures/ipc/environments-tool-owned.json";
import checkedFixtures from "../../../src-tauri/tests/fixtures/ipc/environments-checked.json";
import installFixtures from "../../../src-tauri/tests/fixtures/ipc/install-agent.json";
import { parseEnableEnvironmentDto, parseEnvironmentEntryDto, parseInstallAgentDto } from "../ipc/guards";
import type { EnableEnvironmentDto, EnvironmentEntryDto, InstallAgentDto, IpcError } from "../ipc/types";
import {
  agentText, environmentLabel, environmentRows, gitText, hostOf, listProblem, planView, runEnable, runInstall, scanStatus,
  type EnableApi, type EnablePlan, type InstallApi,
} from "./environments";

const entries = Array.from(environmentFixtures, parseEnvironmentEntryDto);
const entry = (name: string): EnvironmentEntryDto => {
  const found = entries.find((item) => item.name === name);
  if (!found) throw new Error(`missing fixture ${name}`);
  return found;
};
const [planFixture, enabledFixture] = Array.from(enableFixtures, parseEnableEnvironmentDto);
const plan = (changes: Partial<EnablePlan> = {}): EnablePlan => {
  if (planFixture?.outcome !== "plan") throw new Error("fixture order changed");
  return { ...planFixture, ...changes };
};
if (enabledFixture?.outcome !== "enabled") throw new Error("fixture order changed");
const enabled: EnableEnvironmentDto = enabledFixture;

describe("agent text, as the board words it", () => {
  const owned = Array.from(toolOwnedFixtures, parseEnvironmentEntryDto);
  const ownedEntry = (name: string): EnvironmentEntryDto => {
    const found = owned.find((item) => item.name === name);
    if (!found) throw new Error(`missing fixture ${name}`);
    return found;
  };

  it("says Installed with the version for a current agent, enabled or not", () => {
    expect(agentText(entry("Debian"), false)).toBe("Installed · 0.0.0");
    expect(agentText(ownedEntry("Ubuntu-24.04"), false)).toBe("Installed · 0.0.0");
  });

  it("says Update available when the installed agent differs from the bundled one", () => {
    expect(agentText(ownedEntry("Alpine"), false)).toBe("Update available");
  });

  it("says Not installed only where the IPC says there is no agent to run or no version is known for a disabled one", () => {
    expect(agentText(entry("Ubuntu-24.04"), false)).toBe("Not installed");
    expect(agentText(entry("kali-linux"), false)).toBe("Not installed");
  });

  it("gives a failure with its reason and a start as Starting…", () => {
    expect(agentText(entry("Arch"), false)).toBe("Failed · The EvolGit agent did not answer within 30s");
    expect(agentText(entry("Alpine"), false)).toBe("Starting…");
    expect(agentText(entry("Ubuntu-24.04"), true)).toBe("Starting…");
  });

  it("does not claim a version the IPC did not give for a ready agent", () => {
    const { agentVersion: _version, agentUpdateAvailable: _update, ...bare } = entry("Debian");
    expect(agentText(bare, false)).toBe("Installed");
  });

  it("has no agent line for the host", () => {
    expect(agentText(entry("Windows"), false)).toBeUndefined();
  });

  it("says Not checked, never Not installed, for an agent nobody looked at (D-3)", () => {
    const checked = Array.from(checkedFixtures, parseEnvironmentEntryDto);
    const gentoo = checked.find((item) => item.name === "Gentoo");
    const debian = checked.find((item) => item.name === "Debian");
    expect(gentoo?.agent).toEqual({ status: "not_checked" });
    expect(agentText(gentoo as EnvironmentEntryDto, false)).toBe("Not checked");
    // A checked distribution with no agent is the only "not enabled" one that reads Not installed.
    expect(debian?.agent).toEqual({ status: "not_enabled" });
    expect(agentText(debian as EnvironmentEntryDto, false)).toBe("Not installed");
  });
});

describe("git text", () => {
  it("names the version a ready agent reported, without the words git version", () => {
    expect(gitText(entry("Debian"))).toBe("Found · 2.47.3");
  });

  it("is absent when the IPC gave no Git: absence means unknown, so no Not found is invented", () => {
    for (const name of ["Ubuntu-24.04", "kali-linux", "Alpine", "Arch", "Windows"]) expect(gitText(entry(name)), name).toBeUndefined();
  });

  it("keeps a version string it does not recognise as it came", () => {
    const git = { version: "2.50.1", supportsPathFormatAbsolute: true, supportsWorktreeListZ: true };
    expect(gitText({ ...entry("Debian"), git })).toBe("Found · 2.50.1");
  });
});

describe("environment rows", () => {
  const rows = environmentRows(entries, new Set());
  const row = (name: string, from = rows) => {
    const found = from.find((item) => item.name === name);
    if (!found) throw new Error(`missing row ${name}`);
    return found;
  };
  const withOwned = environmentRows(Array.from(toolOwnedFixtures, parseEnvironmentEntryDto), new Set());

  it("lists the distributions only: the host has no row", () => {
    expect(rows.map((item) => item.name)).toEqual(["Debian", "Ubuntu-24.04", "kali-linux", "Alpine", "Arch"]);
  });

  it("shows state as an icon plus text, the WSL version, the default marker, the agent and the Git", () => {
    expect(row("Debian")).toMatchObject({
      stateIcon: "▶", stateText: "Running", version: "WSL 2", isDefault: true, enabled: true,
      agent: "Installed · 0.0.0", git: "Found · 2.47.3", switchLabel: " for Debian",
    });
    expect(row("Ubuntu-24.04")).toMatchObject({ stateIcon: "■", stateText: "Stopped", isDefault: false, agent: "Not installed" });
    expect(row("Ubuntu-24.04").git).toBeUndefined();
    expect(row("kali-linux").version).toBe("WSL 1");
    expect(row("Arch")).toMatchObject({ stateText: "Other state" });
  });

  it("names the owner of a tool-owned distribution and locks its switch and agent action", () => {
    expect(row("docker-desktop", withOwned)).toMatchObject({
      owner: "Managed by Docker Desktop", enabled: false, switchDisabled: true, agent: "Not installed",
    });
    expect(row("docker-desktop", withOwned).repair).toBeUndefined();
    expect(row("docker-desktop", withOwned).git).toBeUndefined();
    expect(row("Debian").owner).toBeUndefined();
  });

  it("suggests the default distribution only while it is not enabled", () => {
    expect(row("Debian").suggested).toBe(false);
    const off = environmentRows([{ ...entry("Debian"), enabled: false, agent: { status: "not_enabled" } }], new Set());
    expect(off[0]?.suggested).toBe(true);
    expect(row("Ubuntu-24.04").suggested).toBe(false);
  });

  it("offers Reinstall agent for a rebuilt agent even with the same version and the switch off", () => {
    const rebuilt: EnvironmentEntryDto = {
      ...entry("Debian"), enabled: false, agent: { status: "not_enabled" }, agentUpdateAvailable: true,
    };
    expect(environmentRows([rebuilt], new Set())).toMatchObject([{
      agent: "Update available", repair: "Reinstall agent", repairLabel: "Reinstall agent (Debian)", enabled: false,
    }]);
  });

  it("offers Reinstall agent for a same-version rebuild when the switch is on", () => {
    const rebuilt = { ...entry("Debian"), agentUpdateAvailable: true };
    expect(environmentRows([rebuilt], new Set())).toMatchObject([{
      agent: "Update available", repair: "Reinstall agent", repairLabel: "Reinstall agent (Debian)", enabled: true,
    }]);
  });

  it("offers Install agent when there is no agent, Reinstall agent when it failed or is out of date, none when current", () => {
    expect(row("Ubuntu-24.04")).toMatchObject({ repair: "Install agent", repairLabel: "Install agent (Ubuntu-24.04)" });
    expect(row("kali-linux").repair).toBe("Install agent");
    expect(row("Arch")).toMatchObject({ repair: "Reinstall agent", repairLabel: "Reinstall agent (Arch)" });
    expect(row("Alpine", withOwned).repair).toBe("Reinstall agent");
    expect(row("Debian").repair).toBeUndefined();
    expect(row("Ubuntu-24.04", withOwned).repair).toBeUndefined();
    expect(row("Alpine").repair).toBeUndefined();
  });

  it("shows Not checked with the board's hint and no agent button for a distribution nobody checked", () => {
    const checked = environmentRows(Array.from(checkedFixtures, parseEnvironmentEntryDto), new Set());
    const gentoo = row("Gentoo", checked);
    expect(gentoo).toMatchObject({ agent: "Not checked", agentHint: " · Press Rescan while it is running to check it." });
    expect(gentoo.repair).toBeUndefined();
    expect(row("Debian", checked).agentHint).toBeUndefined();
    expect(row("Debian", checked)).toMatchObject({ agent: "Not installed", repair: "Install agent" });
    expect(row("Debian").agentHint).toBeUndefined();
  });

  it("never falls back to Not installed when a distribution row carries no agent status (D-3)", () => {
    const { agent: _agent, ...bare } = entry("Ubuntu-24.04");
    const only = environmentRows([bare], new Set())[0];
    expect(only).toMatchObject({ agent: "Not checked" });
    expect(only?.repair).toBeUndefined();
  });

  it("locks the switch and the agent action while the distribution is starting or being enabled here", () => {
    expect(row("Alpine")).toMatchObject({ busy: true, switchDisabled: true });
    expect(row("Debian")).toMatchObject({ busy: false, switchDisabled: false });
    const local = environmentRows(entries, new Set(["Ubuntu-24.04"])).find((item) => item.name === "Ubuntu-24.04");
    expect(local).toMatchObject({ busy: true, switchDisabled: true, agent: "Starting…" });
    expect(local?.repair).toBeUndefined();
  });
});

describe("host", () => {
  it("reads the host name, whether it is Linux and the number of tool-owned distributions left out", () => {
    expect(hostOf(entries)).toEqual({ name: "Windows", linux: false, hidden: 1 });
    expect(hostOf(Array.from(toolOwnedFixtures, parseEnvironmentEntryDto))).toEqual({ name: "Windows", linux: false, hidden: 0 });
    expect(hostOf([{ ...entry("Windows"), name: "Linux" }])).toEqual({ name: "Linux", linux: true, hidden: 1 });
  });

  it("is absent when nothing was listed", () => {
    expect(hostOf([])).toBeUndefined();
  });
});

describe("scan status", () => {
  it("counts every distribution found, tool-owned ones included, and the hidden ones", () => {
    expect(scanStatus(4, 1, false)).toBe("Found 4 distributions · 1 hidden");
    expect(scanStatus(3, 0, false)).toBe("Found 3 distributions");
    expect(scanStatus(1, 0, false)).toBe("Found 1 distribution");
    expect(scanStatus(0, 0, false)).toBe("Found 0 distributions");
  });

  it("announces a rescan in progress", () => {
    expect(scanStatus(3, 1, true)).toBe("Rescanning WSL distributions…");
  });
});

describe("confirmation text", () => {
  it("asks to use the distribution when it is turned on from its switch", () => {
    const view = planView(plan(), { kind: "enable" });
    expect(view.title).toBe("Use Ubuntu-24.04 with EvolGit?");
    expect(view.actionLabel).toBe("Confirm");
  });

  it("names the agent action and the distribution when it comes from Install or Reinstall agent", () => {
    expect(planView(plan(), { kind: "repair", action: "Install agent" }).title).toBe("Install agent in Ubuntu-24.04?");
    expect(planView(plan(), { kind: "repair", action: "Reinstall agent" }).title).toBe("Reinstall agent in Ubuntu-24.04?");
  });

  const installing = { kind: "repair", action: "Install agent" } as const;
  const path = "~/.local/share/evolgit/agent/0.0.0/evolgit-agent";

  it("follows the board's sentences, filled with the plan's own values", () => {
    expect(planView(plan({ willStart: true }), installing).description).toBe(
      `EvolGit will start Ubuntu-24.04 if it is stopped and install its agent, version 0.0.0, at ${path} (~ is your home folder in Ubuntu-24.04).`);
    expect(planView(plan({ willStart: true }), { kind: "enable" }).description).toBe(
      `EvolGit will install its agent in Ubuntu-24.04 if needed (version 0.0.0, at ${path}; ~ is your home folder in Ubuntu-24.04) and start the distribution if it is stopped.`);
  });

  it("mentions starting only when the plan says the distribution will be started", () => {
    for (const purpose of [installing, { kind: "enable" } as const]) {
      const text = planView(plan({ willStart: false }), purpose).description;
      expect(text).not.toMatch(/start|stopped|running/);
      expect(text).toContain("install its agent");
    }
    expect(planView(plan({ willStart: false }), installing).description).toBe(
      `EvolGit will install its agent, version 0.0.0, at ${path} (~ is your home folder in Ubuntu-24.04).`);
    expect(planView(plan({ willStart: false }), { kind: "enable" }).description).toBe(
      `EvolGit will install its agent in Ubuntu-24.04 if needed (version 0.0.0, at ${path}; ~ is your home folder in Ubuntu-24.04).`);
  });

  it("names the agent version and where it is installed", () => {
    const agent = { agentVersion: "1.2.3", agentPath: "~/.local/share/evolgit/agent/1.2.3/evolgit-agent" };
    expect(planView(plan(agent), installing).description).toContain(
      "its agent, version 1.2.3, at ~/.local/share/evolgit/agent/1.2.3/evolgit-agent (~ is your home folder in Ubuntu-24.04).");
    expect(planView(plan(agent), { kind: "enable" }).description).toContain(
      "(version 1.2.3, at ~/.local/share/evolgit/agent/1.2.3/evolgit-agent; ~ is your home folder in Ubuntu-24.04)");
  });

  it("never says Install agent turns the distribution on: it installs without enabling", () => {
    for (const action of ["Install agent", "Reinstall agent"] as const) {
      expect(planView(plan(), { kind: "repair", action }).description).not.toMatch(/turned on|enabled|also/);
    }
    expect(planView(plan(), { kind: "enable" }).description).not.toContain("turned on");
  });
});

describe("enabling flow", () => {
  const apiOf = (...answers: ({ ok: true; value: EnableEnvironmentDto } | { ok: false; error: IpcError })[]) => {
    const enableEnvironment = vi.fn<EnableApi["enableEnvironment"]>();
    for (const answer of answers) enableEnvironment.mockResolvedValueOnce(answer);
    return { api: { enableEnvironment } satisfies EnableApi, enableEnvironment };
  };
  const planned = (token: string, willStart = true): { ok: true; value: EnableEnvironmentDto } =>
    ({ ok: true, value: { ...plan({ willStart }), confirmation: token } });

  it("asks without a token first and sends nothing more when the user cancels", async () => {
    const { api, enableEnvironment } = apiOf(planned("t1"));
    const ask = vi.fn(async (_plan: EnablePlan) => false);
    const outcome = await runEnable(api, "Ubuntu-24.04", ask);
    expect(outcome).toEqual({ kind: "cancelled" });
    expect(enableEnvironment.mock.calls).toEqual([["Ubuntu-24.04", undefined]]);
    expect(ask).toHaveBeenCalledTimes(1);
    expect(ask.mock.calls[0]?.[0].confirmation).toBe("t1");
  });

  it("sends the token of the plan the user approved, and only then", async () => {
    const { api, enableEnvironment } = apiOf(planned("t1"), { ok: true, value: enabled });
    const confirmed = vi.fn();
    const outcome = await runEnable(api, "Ubuntu-24.04", async () => true, confirmed);
    expect(outcome).toEqual({ kind: "enabled", environment: enabled.outcome === "enabled" ? enabled.environment : undefined });
    expect(enableEnvironment.mock.calls).toEqual([["Ubuntu-24.04", undefined], ["Ubuntu-24.04", "t1"]]);
    expect(confirmed).toHaveBeenCalledTimes(1);
  });

  it("shows a fresh plan returned by the confirmation and never confirms it by itself", async () => {
    const { api, enableEnvironment } = apiOf(planned("t1", false), planned("t2", true), { ok: true, value: enabled });
    const seen: [string, boolean][] = [];
    const answers = [true, false];
    const outcome = await runEnable(api, "Ubuntu-24.04", async (shown) => {
      seen.push([shown.confirmation, shown.willStart]);
      return answers.shift() ?? false;
    });
    expect(outcome).toEqual({ kind: "cancelled" });
    expect(seen).toEqual([["t1", false], ["t2", true]]);
    expect(enableEnvironment.mock.calls).toEqual([["Ubuntu-24.04", undefined], ["Ubuntu-24.04", "t1"]]);
  });

  it("enables after the user approves the fresh plan too", async () => {
    const { api, enableEnvironment } = apiOf(planned("t1", false), planned("t2", true), { ok: true, value: enabled });
    const outcome = await runEnable(api, "Ubuntu-24.04", async () => true);
    expect(outcome.kind).toBe("enabled");
    expect(enableEnvironment.mock.calls.map(([, token]) => token)).toEqual([undefined, "t1", "t2"]);
  });

  it("reports a failure of the first call without asking anything", async () => {
    const error: IpcError = { code: "distro_not_found", message: "There is no distribution with the supplied name." };
    const { api } = apiOf({ ok: false, error });
    const ask = vi.fn(async () => true);
    expect(await runEnable(api, "Gone", ask)).toEqual({ kind: "failed", error });
    expect(ask).not.toHaveBeenCalled();
  });

  it("reports a failure of the confirmation", async () => {
    const error: IpcError = { code: "agent_failed", message: "The EvolGit agent did not answer within 30s" };
    const { api } = apiOf(planned("t1"), { ok: false, error });
    expect(await runEnable(api, "Ubuntu-24.04", async () => true)).toEqual({ kind: "failed", error });
  });
});

describe("install agent flow", () => {
  const [installPlanFixture, installedFixture] = Array.from(installFixtures, parseInstallAgentDto);
  if (installPlanFixture?.outcome !== "plan" || installedFixture?.outcome !== "installed") throw new Error("fixture order changed");
  const planned = (token: string, willStart = true): { ok: true; value: InstallAgentDto } =>
    ({ ok: true, value: { ...installPlanFixture, willStart, confirmation: token } });
  const installed: { ok: true; value: InstallAgentDto } = { ok: true, value: installedFixture };
  const apiOf = (...answers: ({ ok: true; value: InstallAgentDto } | { ok: false; error: IpcError })[]) => {
    const installAgent = vi.fn<InstallApi["installAgent"]>();
    for (const answer of answers) installAgent.mockResolvedValueOnce(answer);
    return { api: { installAgent } satisfies InstallApi, installAgent };
  };

  it("asks without a token first and sends nothing more when the user cancels", async () => {
    const { api, installAgent } = apiOf(planned("t1"));
    const ask = vi.fn(async (_plan: EnablePlan) => false);
    expect(await runInstall(api, "Ubuntu-24.04", ask)).toEqual({ kind: "cancelled" });
    expect(installAgent.mock.calls).toEqual([["Ubuntu-24.04", undefined]]);
    expect(ask.mock.calls[0]?.[0].confirmation).toBe("t1");
  });

  it("sends the token of the approved plan only after Confirm and ends installed, never enabled", async () => {
    const { api, installAgent } = apiOf(planned("t1"), installed);
    const confirmed = vi.fn();
    const outcome = await runInstall(api, "Ubuntu-24.04", async () => true, confirmed);
    expect(outcome).toEqual({ kind: "installed", environment: installedFixture.environment });
    expect(outcome.kind === "installed" && outcome.environment.enabled).toBe(false);
    expect(installAgent.mock.calls).toEqual([["Ubuntu-24.04", undefined], ["Ubuntu-24.04", "t1"]]);
    expect(confirmed).toHaveBeenCalledTimes(1);
  });

  it("shows a fresh plan returned by the confirmation and never confirms it by itself", async () => {
    const { api, installAgent } = apiOf(planned("t1", false), planned("t2", true), installed);
    const seen: [string, boolean][] = [];
    const answers = [true, false];
    const outcome = await runInstall(api, "Ubuntu-24.04", async (shown) => {
      seen.push([shown.confirmation, shown.willStart]);
      return answers.shift() ?? false;
    });
    expect(outcome).toEqual({ kind: "cancelled" });
    expect(seen).toEqual([["t1", false], ["t2", true]]);
    expect(installAgent.mock.calls).toEqual([["Ubuntu-24.04", undefined], ["Ubuntu-24.04", "t1"]]);
  });

  it("installs after the user approves the fresh plan too", async () => {
    const { api, installAgent } = apiOf(planned("t1", false), planned("t2", true), installed);
    expect((await runInstall(api, "Ubuntu-24.04", async () => true)).kind).toBe("installed");
    expect(installAgent.mock.calls.map(([, token]) => token)).toEqual([undefined, "t1", "t2"]);
  });

  it("reports a failure without asking, and a failure of the confirmation", async () => {
    const gone: IpcError = { code: "distro_not_found", message: "There is no distribution with the supplied name." };
    const first = apiOf({ ok: false, error: gone });
    const ask = vi.fn(async () => true);
    expect(await runInstall(first.api, "Gone", ask)).toEqual({ kind: "failed", error: gone });
    expect(ask).not.toHaveBeenCalled();
    const failed: IpcError = { code: "agent_failed", message: "timed out" };
    const second = apiOf(planned("t1"), { ok: false, error: failed });
    expect(await runInstall(second.api, "Ubuntu-24.04", async () => true)).toEqual({ kind: "failed", error: failed });
  });

  it("does not need the enabling command at all: its API has no enableEnvironment", () => {
    const { api } = apiOf();
    expect(Object.keys(api)).toEqual(["installAgent"]);
  });
});

describe("list problems", () => {
  it("reads wsl_unavailable as WSL not installed on this PC", () => {
    expect(listProblem({ code: "wsl_unavailable", message: "WSL launcher was not found: wsl.exe" })).toEqual({ kind: "missing" });
  });

  it("reads wsl_list_failed as WSL not listable, carrying the real message unchanged", () => {
    const message = "wsl.exe --list --verbose: failed: Catastrophic failure\nError code: Wsl/Service/E_UNEXPECTED";
    expect(listProblem({ code: "wsl_list_failed", message })).toEqual({ kind: "failed", detail: message });
  });

  it("leaves every other error to the generic banner", () => {
    expect(listProblem({ code: "internal_error", message: "boom" })).toBeUndefined();
    expect(listProblem({ code: "agent_failed", message: "x" })).toBeUndefined();
  });
});

describe("the WSL problem of the host entry", () => {
  const host = { name: "Windows", kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false, hiddenToolOwned: 0 } as const;
  const message = "wsl.exe --list --verbose: failed: Catastrophic failure\nError code: Wsl/Service/E_UNEXPECTED";

  it("is the board's WSL missing state for wsl_unavailable and WSL not listable for wsl_list_failed, with the real message", () => {
    expect(hostOf([{ ...host, wslProblem: { code: "wsl_unavailable", message: "WSL launcher was not found: wsl.exe" } }]))
      .toMatchObject({ name: "Windows", problem: { kind: "missing" } });
    expect(hostOf([{ ...host, wslProblem: { code: "wsl_list_failed", message } }]))
      .toMatchObject({ problem: { kind: "failed", detail: message } });
  });

  it("is absent when WSL listed fine and on a Linux host", () => {
    expect(hostOf([host])?.problem).toBeUndefined();
    expect(hostOf([{ ...host, name: "Linux" }])?.problem).toBeUndefined();
  });

  it("still yields the rows of the entries that were listed beside it", () => {
    const debian = { name: "Debian", kind: "wsl", state: "other", isDefault: false, enabled: true, toolOwned: false, agent: { status: "ready" } } as const;
    const entries = [{ ...host, wslProblem: { code: "wsl_list_failed", message } }, debian] as const;
    expect(environmentRows(entries, new Set()).map((row) => row.name)).toEqual(["Debian"]);
  });
});

describe("environment label", () => {
  const native = { kind: "native" } as const;
  it("names the distribution for a WSL repository", () => {
    expect(environmentLabel({ kind: "wsl", distro: "Debian" }, "/home/u/repo")).toBe("WSL · Debian");
  });

  it("says Windows for native Windows locations and Linux for a Linux path", () => {
    expect(environmentLabel(native, "C:\\Users\\me\\repo")).toBe("Windows");
    expect(environmentLabel(native, "D:/repo")).toBe("Windows");
    expect(environmentLabel(native, "\\\\wsl.localhost\\Debian\\home\\u\\repo")).toBe("Windows");
    expect(environmentLabel(native, "//wsl.localhost/Debian/repo/main")).toBe("Windows");
    expect(environmentLabel(native, "/home/me/repo")).toBe("Linux");
  });
});
