import { expect, it } from "vitest";
import { createMockEnvironments } from "./mock-environments";
import type { EnableEnvironmentDto, EnvironmentEntryDto, InstallAgentDto } from "./types";

const fast = { delayMs: 0, enableMs: 20 };
const value = <T>(result: { ok: true; value: T } | { ok: false; error: unknown }): T => {
  if (!result.ok) throw new Error(`unexpected failure ${JSON.stringify(result.error)}`);
  return result.value;
};
const plan = (answer: EnableEnvironmentDto) => {
  if (answer.outcome !== "plan") throw new Error("expected a plan");
  return answer;
};
const named = (entries: EnvironmentEntryDto[], name: string) => entries.find((entry) => entry.name === name);

it("lists a Windows host with one distribution per agent status, hiding tool-owned ones until asked", async () => {
  const mock = createMockEnvironments("windows", fast);
  const shown = value(await mock.listEnvironments(false));
  expect(shown[0]).toMatchObject({ name: "Windows", kind: "native" });
  expect(new Set(shown.map((entry) => entry.agent?.status))).toEqual(
    new Set([undefined, "ready", "not_enabled", "not_checked", "install_needed", "starting", "failed"]));
  expect(named(shown, "docker-desktop")).toBeUndefined();
  expect(named(value(await mock.rescanEnvironments(true)), "docker-desktop")).toBeDefined();
});

it("counts the tool-owned distributions it leaves out, names their owner and never enables them", async () => {
  const mock = createMockEnvironments("windows", fast);
  expect(value(await mock.listEnvironments(false))[0]).toMatchObject({ hiddenToolOwned: 1 });
  const all = value(await mock.listEnvironments(true));
  expect(all[0]).toMatchObject({ hiddenToolOwned: 0 });
  expect(named(all, "docker-desktop")).toMatchObject({ toolOwned: true, owner: "Docker Desktop", enabled: false });
  expect(named(all, "Debian")).toMatchObject({ toolOwned: false });
  expect(named(all, "Debian")).not.toHaveProperty("owner");
  for (const confirmation of [undefined, "mock-token-1"]) {
    expect(await mock.enableEnvironment("docker-desktop", confirmation)).toMatchObject({ ok: false, error: { code: "tool_owned_distribution" } });
  }
  expect(named(value(await mock.listEnvironments(true)), "docker-desktop")).toMatchObject({ enabled: false });
});

it("reports the Git and version of a ready agent and only the installed version of a disabled one", async () => {
  const mock = createMockEnvironments("windows", fast);
  const shown = value(await mock.listEnvironments(false));
  expect(named(shown, "Debian")).toMatchObject({ git: { version: "git version 2.47.3" }, agentVersion: "0.1.0", agentUpdateAvailable: false });
  expect(named(shown, "Ubuntu-24.04")).toMatchObject({ agentVersion: "0.0.9", agentUpdateAvailable: true });
  expect(named(shown, "Ubuntu-24.04")).not.toHaveProperty("git");
  expect(named(shown, "kali-linux")).not.toHaveProperty("agentVersion");
  const { confirmation } = plan(value(await mock.enableEnvironment("Ubuntu-24.04")));
  const done = value(await mock.enableEnvironment("Ubuntu-24.04", confirmation));
  expect(done).toMatchObject({ environment: { agentVersion: "0.1.0", agentUpdateAvailable: false, git: { version: "git version 2.43.0" } } });
  value(await mock.disableEnvironment("Ubuntu-24.04"));
  const disabled = named(value(await mock.listEnvironments(false)), "Ubuntu-24.04");
  expect(disabled).toMatchObject({ enabled: false, agentVersion: "0.1.0", agentUpdateAvailable: false });
  expect(disabled).not.toHaveProperty("git");
});

it("ties the Git of a distribution to its effective agent status, on both transitions (R2-002/R3-003)", async () => {
  const mock = createMockEnvironments("windows", fast);
  const debian = async () => named(value(await mock.listEnvironments(false)), "Debian");
  expect(await debian()).toMatchObject({ agent: { status: "ready" }, git: { version: "git version 2.47.3" } });
  // ready -> starting: enabling it again keeps the row but the agent is not ready, so no Git is reported.
  const { confirmation } = plan(value(await mock.enableEnvironment("Debian")));
  const pending = mock.enableEnvironment("Debian", confirmation);
  const starting = await debian();
  expect(starting?.agent).toEqual({ status: "starting" });
  expect(starting).not.toHaveProperty("git");
  value(await pending);
  expect(await debian()).toMatchObject({ agent: { status: "ready" }, git: { version: "git version 2.47.3" } });
  // ready -> not enabled: the agent is gone, and so is the Git, until the agent is ready again.
  value(await mock.disableEnvironment("Debian"));
  const off = await debian();
  expect(off?.agent).toEqual({ status: "not_enabled" });
  expect(off).not.toHaveProperty("git");
  const again = plan(value(await mock.enableEnvironment("Debian")));
  value(await mock.enableEnvironment("Debian", again.confirmation));
  expect(await debian()).toMatchObject({ agent: { status: "ready" }, git: { version: "git version 2.47.3" } });
});

it("never reports a Git or a version for a row whose effective status is not ready or not enabled", async () => {
  const shown = value(await createMockEnvironments("windows", fast).listEnvironments(false));
  for (const entry of shown) {
    const status = entry.agent?.status;
    if (status !== "ready") expect(entry, entry.name).not.toHaveProperty("git");
    if (status === "install_needed") expect(entry, entry.name).not.toHaveProperty("agentVersion");
  }
});

it("refuses a tool-owned name before looking the distribution up, for any spelling, with or without a token (R2-004/R3-004)", async () => {
  for (const host of ["windows", "nowsl"] as const) {
    const mock = createMockEnvironments(host, fast);
    for (const name of ["docker-desktop", "Docker-Desktop", "DOCKER-DESKTOP-DATA", "rancher-desktop", "Rancher-Desktop-Data"]) {
      for (const confirmation of [undefined, "mock-token-1", ""]) {
        expect(await mock.enableEnvironment(name, confirmation), `${host} ${name} ${confirmation}`)
          .toMatchObject({ ok: false, error: { code: "tool_owned_distribution" } });
      }
    }
    const refused = await mock.enableEnvironment("rancher-desktop");
    expect(refused).toMatchObject({ ok: false, error: { message: "rancher-desktop is managed by Rancher Desktop and cannot be used with EvolGit" } });
  }
  // A user distribution that merely looks alike is not tool-owned, and a missing one is still not found.
  const mock = createMockEnvironments("windows", fast);
  expect(await mock.enableEnvironment("docker-desktop-2")).toMatchObject({ ok: false, error: { code: "distro_not_found" } });
  expect(await mock.enableEnvironment("Gone")).toMatchObject({ ok: false, error: { code: "distro_not_found" } });
});

it("keeps wsl_unavailable first on a Linux host, even for a tool-owned name", async () => {
  const mock = createMockEnvironments("linux", fast);
  expect(await mock.enableEnvironment("docker-desktop")).toMatchObject({ ok: false, error: { code: "wsl_unavailable" } });
});

it("lists no distributions on a Windows that has none, with nothing hidden", async () => {
  const mock = createMockEnvironments("nodistros", fast);
  expect(value(await mock.listEnvironments(false))).toEqual([
    { name: "Windows", kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false, hiddenToolOwned: 0 },
  ]);
});

it("lists only Linux on a Linux host and refuses to enable anything", async () => {
  const mock = createMockEnvironments("linux", fast);
  expect(value(await mock.listEnvironments(true))).toEqual([
    { name: "Linux", kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false, hiddenToolOwned: 0 },
  ]);
  expect(await mock.enableEnvironment("Debian")).toMatchObject({ ok: false, error: { code: "wsl_unavailable" } });
});

it("plans first: it starts a stopped distribution and not a running one, and a wrong token is a plan again", async () => {
  const mock = createMockEnvironments("windows", fast);
  expect(plan(value(await mock.enableEnvironment("Ubuntu-24.04"))).willStart).toBe(true);
  expect(plan(value(await mock.enableEnvironment("Fedora"))).willStart).toBe(false);
  expect(plan(value(await mock.enableEnvironment("Fedora", "guess")))).toMatchObject({ distro: "Fedora" });
  expect(await mock.enableEnvironment("Gone")).toMatchObject({ ok: false, error: { code: "distro_not_found" } });
});

it("shows starting while it enables, then ready, and disabling leaves it not enabled", async () => {
  const mock = createMockEnvironments("windows", fast);
  const { confirmation } = plan(value(await mock.enableEnvironment("Ubuntu-24.04")));
  const pending = mock.enableEnvironment("Ubuntu-24.04", confirmation);
  expect(named(value(await mock.listEnvironments(false)), "Ubuntu-24.04")?.agent).toEqual({ status: "starting" });
  const done = value(await pending);
  expect(done).toMatchObject({ outcome: "enabled", environment: { name: "Ubuntu-24.04", enabled: true, agent: { status: "ready" } } });
  expect(value(await mock.disableEnvironment("Ubuntu-24.04"))).toBeUndefined();
  expect(named(value(await mock.listEnvironments(false)), "Ubuntu-24.04")).toMatchObject({ enabled: false, agent: { status: "not_enabled" } });
});

it("answers a confirmation for Fedora with a fresh plan because it stopped meanwhile", async () => {
  const mock = createMockEnvironments("windows", fast);
  const first = plan(value(await mock.enableEnvironment("Fedora")));
  const fresh = plan(value(await mock.enableEnvironment("Fedora", first.confirmation)));
  expect(fresh).toMatchObject({ willStart: true });
  expect(fresh.confirmation).not.toBe(first.confirmation);
  expect(value(await mock.enableEnvironment("Fedora", fresh.confirmation)).outcome).toBe("enabled");
});

it("keeps one pending token per distribution: a plan of the other operation replaces it (R1-004/R3-004)", async () => {
  const mock = createMockEnvironments("windows", fast);
  const install = installPlan(value(await mock.installAgent("Gentoo")));
  const enable = plan(value(await mock.enableEnvironment("Gentoo")));
  // The earlier install token is dead: it answers a plan again and installs nothing.
  const again = await mock.installAgent("Gentoo", install.confirmation);
  expect(installPlan(value(again)).confirmation).not.toBe(install.confirmation);
  // That plan replaced the enabling's token in turn.
  expect(plan(value(await mock.enableEnvironment("Gentoo", enable.confirmation))).confirmation).not.toBe(enable.confirmation);
  expect(mock.isEnabled("Gentoo")).toBe(false);
  // Another distribution's plan leaves it alone.
  const other = installPlan(value(await mock.installAgent("Fedora")));
  const mine = installPlan(value(await mock.installAgent("Gentoo")));
  installPlan(value(await mock.installAgent("Fedora")));
  expect(value(await mock.installAgent("Gentoo", mine.confirmation)).outcome).toBe("installed");
  expect(other.confirmation).not.toBe(mine.confirmation);
});

it("never reports an enabled distribution as stopped, like the backend (the kali-linux row)", async () => {
  const shown = value(await createMockEnvironments("windows", fast).listEnvironments(true));
  for (const entry of shown) if (entry.kind === "wsl" && entry.enabled) expect(entry.state, entry.name).not.toBe("stopped");
  expect(named(shown, "kali-linux")).toMatchObject({ enabled: true, state: "running", agent: { status: "install_needed" } });
});

it("lists without checking any agent and checks the running, not enabled ones only on rescan", async () => {
  const mock = createMockEnvironments("windows", fast);
  const listed = value(await mock.listEnvironments(false));
  expect(named(listed, "Fedora")).toMatchObject({ state: "running", agent: { status: "not_checked" } });
  expect(named(listed, "Gentoo")).toMatchObject({ state: "stopped", agent: { status: "not_checked" } });
  // Listing again still checks nothing.
  expect(named(value(await mock.listEnvironments(false)), "Fedora")?.agent).toEqual({ status: "not_checked" });
  const scanned = value(await mock.rescanEnvironments(false));
  // Fedora runs, so it was looked at and has no agent; Gentoo is stopped, so it was never touched.
  expect(named(scanned, "Fedora")).toMatchObject({ agent: { status: "not_enabled" } });
  expect(named(scanned, "Fedora")).not.toHaveProperty("agentVersion");
  expect(named(scanned, "Gentoo")?.agent).toEqual({ status: "not_checked" });
  // The result stays for later listings.
  expect(named(value(await mock.listEnvironments(false)), "Fedora")?.agent).toEqual({ status: "not_enabled" });
});

it("installing on an enabled distribution whose agent is missing restarts its client: ready, still enabled, as the backend does", async () => {
  const mock = createMockEnvironments("windows", fast);
  const { confirmation } = installPlan(value(await mock.installAgent("kali-linux")));
  const done = value(await mock.installAgent("kali-linux", confirmation));
  expect(done).toMatchObject({ outcome: "installed", environment: { enabled: true, agent: { status: "ready" }, agentVersion: "0.1.0" } });
  expect(mock.isEnabled("kali-linux")).toBe(true);
  expect(named(value(await mock.listEnvironments(false)), "kali-linux")).toMatchObject({ enabled: true, agent: { status: "ready" } });
});

it("installing on a distribution that is not enabled never restarts anything or enables it", async () => {
  const mock = createMockEnvironments("windows", fast);
  const { confirmation } = installPlan(value(await mock.installAgent("Ubuntu-24.04")));
  const done = value(await mock.installAgent("Ubuntu-24.04", confirmation));
  expect(done).toMatchObject({ outcome: "installed", environment: { enabled: false, agent: { status: "not_enabled" } } });
  expect(mock.isEnabled("Ubuntu-24.04")).toBe(false);
});

it("lists Windows with a wsl_list_failed problem and the real message for a Windows whose WSL cannot be listed", async () => {
  const mock = createMockEnvironments("listfailed", fast);
  const listed = [{
    name: "Windows", kind: "native", enabled: true,
    wslProblem: { code: "wsl_list_failed", message: expect.stringContaining("wsl.exe --list --verbose: failed:") },
  }];
  expect(value(await mock.listEnvironments(false))).toMatchObject(listed);
  expect(value(await mock.listEnvironments(false))).toHaveLength(1);
  expect(value(await mock.rescanEnvironments(true))).toMatchObject(listed);
  expect(value(await mock.rescanEnvironments(true))).toHaveLength(1);
  // Enabling and installing still fail with the reason: there is no listing to plan from.
  const failed = { ok: false, error: { code: "wsl_list_failed", message: expect.stringContaining("wsl.exe --list --verbose: failed:") } };
  expect(await mock.enableEnvironment("Debian")).toMatchObject(failed);
  expect(await mock.installAgent("Debian")).toMatchObject(failed);
  // The name alone still decides for tool-owned distributions, before any listing.
  expect(await mock.installAgent("docker-desktop")).toMatchObject({ ok: false, error: { code: "tool_owned_distribution" } });
});

it("repairs an install-needed agent and fails the repair of a failed one with a stable error", async () => {
  const mock = createMockEnvironments("windows", fast);
  const kali = plan(value(await mock.enableEnvironment("kali-linux")));
  expect(value(await mock.enableEnvironment("kali-linux", kali.confirmation))).toMatchObject({
    outcome: "enabled", environment: { agent: { status: "ready" } } });
  const arch = plan(value(await mock.enableEnvironment("Arch")));
  expect(await mock.enableEnvironment("Arch", arch.confirmation)).toMatchObject({ ok: false, error: { code: "agent_failed" } });
});

it("lists Windows with a wsl_unavailable problem for a Windows without WSL", async () => {
  const mock = createMockEnvironments("nowsl", fast);
  for (const answer of [await mock.listEnvironments(false), await mock.rescanEnvironments(false)]) {
    expect(value(answer)).toEqual([
      { name: "Windows", kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false, hiddenToolOwned: 0,
        wslProblem: { code: "wsl_unavailable", message: "WSL launcher was not found: wsl.exe" } },
    ]);
  }
});

const installPlan = (answer: InstallAgentDto) => {
  if (answer.outcome !== "plan") throw new Error("expected a plan");
  return answer;
};

it("installs the agent without enabling: plan first, its own single-use token, the distribution stays off", async () => {
  const mock = createMockEnvironments("windows", fast);
  const before = named(value(await mock.listEnvironments(false)), "Gentoo");
  expect(before).toMatchObject({ enabled: false, state: "stopped", agent: { status: "not_checked" } });
  expect(before).not.toHaveProperty("agentVersion");

  const { confirmation, willStart } = installPlan(value(await mock.installAgent("Gentoo")));
  expect(willStart).toBe(true);
  // An enabling's plan does not confirm an install, and nothing was done.
  const enabling = plan(value(await mock.enableEnvironment("Gentoo")));
  expect(installPlan(value(await mock.installAgent("Gentoo", enabling.confirmation))).confirmation).not.toBe(enabling.confirmation);
  expect(mock.isEnabled("Gentoo")).toBe(false);

  const fresh = installPlan(value(await mock.installAgent("Gentoo"))).confirmation;
  expect(fresh).not.toBe(confirmation);
  const done = value(await mock.installAgent("Gentoo", fresh));
  expect(done).toMatchObject({ outcome: "installed", environment: { name: "Gentoo", enabled: false, state: "running", agent: { status: "not_enabled" }, agentVersion: "0.1.0", agentUpdateAvailable: false } });
  expect(mock.isEnabled("Gentoo")).toBe(false);
  expect(named(value(await mock.listEnvironments(false)), "Gentoo")).toMatchObject({ enabled: false, agent: { status: "not_enabled" }, agentVersion: "0.1.0" });
  // Single use.
  expect(installPlan(value(await mock.installAgent("Gentoo", fresh))).confirmation).not.toBe(fresh);
});

it("keeps an enabled distribution enabled when its agent is installed again", async () => {
  const mock = createMockEnvironments("windows", fast);
  const { confirmation } = installPlan(value(await mock.installAgent("Debian")));
  const done = value(await mock.installAgent("Debian", confirmation));
  expect(done).toMatchObject({ outcome: "installed", environment: { enabled: true, agent: { status: "ready" } } });
  expect(mock.isEnabled("Debian")).toBe(true);
});

it("refuses install_agent like enable_environment: tool-owned by name, Linux, no WSL, unknown, failing", async () => {
  const mock = createMockEnvironments("windows", fast);
  for (const confirmation of [undefined, "mock-token-1"]) {
    expect(await mock.installAgent("Docker-Desktop", confirmation)).toMatchObject({ ok: false, error: { code: "tool_owned_distribution" } });
  }
  expect(await mock.installAgent("NoSuch")).toMatchObject({ ok: false, error: { code: "distro_not_found" } });
  const { confirmation } = installPlan(value(await mock.installAgent("Arch")));
  expect(await mock.installAgent("Arch", confirmation)).toMatchObject({ ok: false, error: { code: "agent_failed" } });
  expect(await createMockEnvironments("linux", fast).installAgent("docker-desktop")).toMatchObject({ ok: false, error: { code: "wsl_unavailable" } });
  expect(await createMockEnvironments("nowsl", fast).installAgent("Debian")).toMatchObject({ ok: false, error: { code: "wsl_unavailable" } });
});
