import { describe, expect, it, vi } from "vitest";
import enableFixtures from "../../../src-tauri/tests/fixtures/ipc/enable-environment.json";
import environmentFixtures from "../../../src-tauri/tests/fixtures/ipc/environments.json";
import { parseEnableEnvironmentDto, parseEnvironmentEntryDto } from "../ipc/guards";
import type { EnableEnvironmentDto, EnvironmentEntryDto, IpcError } from "../ipc/types";
import {
  agentStatusText, environmentLabel, environmentRows, planView, runEnable, scanStatus,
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

describe("agent status text", () => {
  it("says each status in words, never by colour alone", () => {
    expect(agentStatusText(entry("Ubuntu-24.04"))).toBe("Not enabled");
    expect(agentStatusText(entry("kali-linux"))).toBe("Install needed");
    expect(agentStatusText(entry("Alpine"))).toBe("Starting…");
    expect(agentStatusText(entry("Debian"))).toBe("Ready");
  });

  it("gives a failure with its code and message", () => {
    expect(agentStatusText(entry("Arch"))).toBe("Failed · agent_failed: The EvolGit agent did not answer within 30s");
  });

  it("has no agent line for the host", () => {
    expect(agentStatusText(entry("Windows"))).toBeUndefined();
  });
});

describe("environment rows", () => {
  const rows = environmentRows(entries, new Set());
  const row = (name: string) => {
    const found = rows.find((item) => item.name === name);
    if (!found) throw new Error(`missing row ${name}`);
    return found;
  };

  it("lists the host first, always available and without a switch", () => {
    expect(rows[0]).toMatchObject({ name: "Windows", host: true, stateText: "Running", switchDisabled: true });
    expect(rows[0]?.agent).toBeUndefined();
    expect(rows[0]?.version).toBeUndefined();
    expect(rows[0]?.note).toBe("Always available");
  });

  it("shows state as an icon plus text, the WSL version and the default marker", () => {
    expect(row("Debian")).toMatchObject({
      stateIcon: "▶", stateText: "Running", version: "WSL 2", isDefault: true, enabled: true, agent: "Ready",
      switchLabel: " for Debian",
    });
    expect(row("Ubuntu-24.04")).toMatchObject({ stateIcon: "■", stateText: "Stopped", isDefault: false });
    expect(row("kali-linux").version).toBe("WSL 1");
    expect(row("Arch")).toMatchObject({ stateText: "Other state" });
  });

  it("suggests the default distribution only while it is not enabled", () => {
    expect(row("Debian").suggested).toBe(false);
    const off = environmentRows([{ ...entry("Debian"), enabled: false, agent: { status: "not_enabled" } }], new Set());
    expect(off[0]?.suggested).toBe(true);
    expect(row("Ubuntu-24.04").suggested).toBe(false);
  });

  it("offers an agent action only where the agent needs installing or repairing", () => {
    expect(row("kali-linux").repair).toBe("Install agent");
    expect(row("Arch").repair).toBe("Reinstall agent");
    expect(row("Debian").repair).toBeUndefined();
    expect(row("Ubuntu-24.04").repair).toBeUndefined();
  });

  it("locks the switch while the distribution is starting or being enabled here", () => {
    expect(row("Alpine")).toMatchObject({ busy: true, switchDisabled: true });
    expect(row("Debian")).toMatchObject({ busy: false, switchDisabled: false });
    const local = environmentRows(entries, new Set(["Ubuntu-24.04"])).find((item) => item.name === "Ubuntu-24.04");
    expect(local).toMatchObject({ busy: true, switchDisabled: true, agent: "Starting…" });
    expect(local?.repair).toBeUndefined();
  });
});

describe("scan status", () => {
  it("counts distributions and announces rescans", () => {
    expect(scanStatus(3, false)).toBe("Found 3 distributions");
    expect(scanStatus(1, false)).toBe("Found 1 distribution");
    expect(scanStatus(0, false)).toBe("No distributions found");
    expect(scanStatus(3, true)).toBe("Rescanning WSL distributions…");
  });
});

describe("plan text", () => {
  it("says the distribution will be started when the plan says so", () => {
    const view = planView(plan({ willStart: true }));
    expect(view.title).toBe("Use Ubuntu-24.04 with EvolGit?");
    expect(view.lines[0]).toBe("Ubuntu-24.04 is stopped. EvolGit will start it.");
  });

  it("says it will not start a running distribution", () => {
    const view = planView(plan({ willStart: false }));
    expect(view.lines[0]).toBe("Ubuntu-24.04 is running. EvolGit will not start it.");
    expect(view.lines.join(" ")).not.toMatch(/will start it/);
  });

  it("names the agent version and where it is installed, and that disabling keeps it", () => {
    const view = planView(plan({ agentVersion: "1.2.3", agentPath: "~/.local/share/evolgit/agent/1.2.3/evolgit-agent" }));
    expect(view.lines[1]).toBe(
      "EvolGit will install its agent, version 1.2.3, at ~/.local/share/evolgit/agent/1.2.3/evolgit-agent (~ is your home folder in Ubuntu-24.04).");
    expect(view.lines[2]).toBe("Turning the distribution off later leaves the agent installed.");
    expect(view.actionLabel).toBe("Enable");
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
