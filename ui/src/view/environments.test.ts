import { describe, expect, it, vi } from "vitest";
import enableFixtures from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import environmentFixtures from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import toolOwnedFixtures from "../../../src-tauri/tests/fixtures/ipc/environments-tool-owned.json";
import { parseEnableEnvironmentDto, parseEnvironmentEntryDto } from "../ipc/guards";
import type { EnableEnvironmentDto, EnvironmentEntryDto, IpcError } from "../ipc/types";
import {
  agentText, environmentLabel, environmentRows, gitText, hostOf, planView, runEnable, scanStatus,
  type EnableApi, type EnablePlan,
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

  it("offers Install agent when there is no agent, Reinstall agent when it failed or is out of date, none when current", () => {
    expect(row("Ubuntu-24.04")).toMatchObject({ repair: "Install agent", repairLabel: "Install agent (Ubuntu-24.04)" });
    expect(row("kali-linux").repair).toBe("Install agent");
    expect(row("Arch")).toMatchObject({ repair: "Reinstall agent", repairLabel: "Reinstall agent (Arch)" });
    expect(row("Alpine", withOwned).repair).toBe("Reinstall agent");
    expect(row("Debian").repair).toBeUndefined();
    expect(row("Ubuntu-24.04", withOwned).repair).toBeUndefined();
    expect(row("Alpine").repair).toBeUndefined();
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
    expect(planView(plan(), { kind: "repair", action: "Install agent", enabled: true }).title).toBe("Install agent in Ubuntu-24.04?");
    expect(planView(plan(), { kind: "repair", action: "Reinstall agent", enabled: true }).title).toBe("Reinstall agent in Ubuntu-24.04?");
  });

  it("says the distribution will be started when the plan says so", () => {
    const text = planView(plan({ willStart: true }), { kind: "enable" }).description;
    expect(text).toMatch(/^EvolGit will start Ubuntu-24\.04, which is stopped, and install its agent/);
  });

  it("says it will not start a running distribution", () => {
    const text = planView(plan({ willStart: false }), { kind: "enable" }).description;
    expect(text).toMatch(/^Ubuntu-24\.04 is running, so EvolGit will not start it\./);
    expect(text).not.toMatch(/will start/);
  });

  it("names the agent version and where it is installed", () => {
    const text = planView(plan({ agentVersion: "1.2.3", agentPath: "~/.local/share/evolgit/agent/1.2.3/evolgit-agent" }), { kind: "enable" }).description;
    expect(text).toContain("its agent, version 1.2.3, at ~/.local/share/evolgit/agent/1.2.3/evolgit-agent (~ is your home folder in Ubuntu-24.04).");
  });

  it("says that Install agent on a distribution that is off also turns it on: the IPC has no install-only call", () => {
    const off = planView(plan(), { kind: "repair", action: "Install agent", enabled: false }).description;
    expect(off).toContain("Ubuntu-24.04 will also be turned on for EvolGit.");
    const on = planView(plan(), { kind: "repair", action: "Reinstall agent", enabled: true }).description;
    expect(on).not.toContain("turned on");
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
