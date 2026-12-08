import { expect, it } from "vitest";
import { createMockEnvironments } from "./mock-environments";
import type { EnableEnvironmentDto, EnvironmentEntryDto } from "./types";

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
    new Set([undefined, "ready", "not_enabled", "install_needed", "starting", "failed"]));
  expect(named(shown, "docker-desktop")).toBeUndefined();
  expect(named(value(await mock.rescanEnvironments(true)), "docker-desktop")).toBeDefined();
});

it("lists only Linux on a Linux host and refuses to enable anything", async () => {
  const mock = createMockEnvironments("linux", fast);
  expect(value(await mock.listEnvironments(true))).toEqual([
    { name: "Linux", kind: "native", state: "running", isDefault: false, enabled: true },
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

it("repairs an install-needed agent and fails the repair of a failed one with a stable error", async () => {
  const mock = createMockEnvironments("windows", fast);
  const kali = plan(value(await mock.enableEnvironment("kali-linux")));
  expect(value(await mock.enableEnvironment("kali-linux", kali.confirmation))).toMatchObject({
    outcome: "enabled", environment: { agent: { status: "ready" } } });
  const arch = plan(value(await mock.enableEnvironment("Arch")));
  expect(await mock.enableEnvironment("Arch", arch.confirmation)).toMatchObject({ ok: false, error: { code: "agent_failed" } });
});

it("answers wsl_unavailable for a Windows without WSL", async () => {
  const mock = createMockEnvironments("nowsl", fast);
  expect(await mock.listEnvironments(false)).toMatchObject({ ok: false, error: { code: "wsl_unavailable" } });
  expect(await mock.rescanEnvironments(false)).toMatchObject({ ok: false, error: { code: "wsl_unavailable" } });
});
