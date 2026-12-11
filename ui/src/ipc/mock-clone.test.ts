import { beforeEach, expect, it } from "vitest";
import { mockIpcClient as mock, resetMockIpc } from "./mock";
import type { AcceptHostKeyDto, CloneEventDto, CloneFinalDto, ClonePlanDto } from "./types";

// Each test starts from the mock's own scenarios: no open tabs, nothing accepted.
beforeEach(resetMockIpc);

const plan = (url: string, folder = "parser"): ClonePlanDto => ({ parent: "/demo/dev", folder, url });
const FINGERPRINT = "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n";
const CHANGED = "SHA256:9zY8xW7vU6tS5rQ4pO3nM2lK1jI0hG9fE8dC7bA6zY5";

// Runs a clone and resolves with every event and the terminal result.
async function cloned(clonePlan: ClonePlanDto) {
  const events: CloneEventDto[] = [];
  let operationId = "";
  const done = new Promise<CloneFinalDto>((resolve) => {
    void mock.clone(clonePlan, (event) => {
      events.push(event);
      if (event.event === "finished") resolve(event.result);
    }).then((started) => {
      if (started.ok) operationId = started.value.operationId;
      else resolve({ outcome: "error", code: started.error.code, message: started.error.message });
    });
  });
  const result = await done;
  return { events, result, operationId };
}

it("clones a URL with phases and opens the tab it wrote, once", async () => {
  const { events, result } = await cloned(plan("https://git.example.invalid/ok/parser.git"));
  expect(result.outcome).toBe("cloned");
  if (result.outcome !== "cloned") return;
  expect(result.destination.display).toBe("/demo/dev/parser");
  expect(result.repository.root.display).toBe("/demo/dev/parser");
  const phases = events.flatMap((event) => event.event === "phase" ? [event.phase] : []);
  expect(phases).toEqual(["counting", "receiving", "resolvingDeltas", "updatingFiles"]);
  expect(events.filter((event) => event.event === "finished")).toHaveLength(1);
  // The clone's tab is in the mock's registry: its worktree is the destination.
  const worktrees = await mock.listWorktrees(result.repository.id);
  expect(worktrees.ok && worktrees.value[0]?.path.display).toBe("/demo/dev/parser");
});

it("reports an unknown host key, writes only after the confirmation and then clones", async () => {
  const ssh = plan("git@git.example.invalid:hostkey/parser.git");
  const first = await cloned(ssh);
  expect(first.result.outcome).toBe("hostKeyRequired");
  if (first.result.outcome !== "hostKeyRequired") return;
  const { report } = first.result;
  expect(report.host).toBe("git.example.invalid");
  expect(report.port).toBe(22);
  expect(report.state).toBe("unknown");
  expect(report.keys[0]?.fingerprintSha256).toBe(FINGERPRINT);
  // Nothing was cloned before the confirmation.
  expect((await mock.listWorktrees("mock-1")).ok).toBe(false);

  const accepted = await mock.acceptHostKey({
    environment: report.environment, host: report.host, port: report.port,
    keyType: report.keys[0]?.keyType ?? "", fingerprintSha256: report.keys[0]?.fingerprintSha256 ?? "",
  });
  expect(accepted).toEqual({ ok: true, value: { outcome: "written", path: { display: "/home/demo/.ssh/known_hosts", raw: expect.any(String) } } });
  // A second acceptance of the same key writes nothing.
  const again = await mock.acceptHostKey({
    environment: report.environment, host: report.host, port: report.port,
    keyType: "ssh-ed25519", fingerprintSha256: FINGERPRINT,
  });
  expect(again.ok && again.value).toEqual({ outcome: "alreadyKnown" });
  // The retry clones, because the key is trusted now.
  expect((await cloned(ssh)).result.outcome).toBe("cloned");
});

it("never accepts a changed host key, and shows the key type the server presents", async () => {
  const changed = await cloned(plan("git@git.example.invalid:changedkey/parser.git"));
  expect(changed.result.outcome).toBe("hostKeyChanged");
  if (changed.result.outcome !== "hostKeyChanged") return;
  expect(changed.result.report.state).toBe("changed");
  // The board's changed-key screen draws an RSA key: the report names the key it presents, not one the UI chose.
  expect(changed.result.report.keys[0]?.keyType).toBe("ssh-rsa");
  expect(changed.result.report.keys[0]?.fingerprintSha256).toBe(CHANGED);
  const refused = await mock.acceptHostKey({
    environment: changed.result.report.environment, host: "git.example.invalid", port: 22,
    keyType: "ssh-rsa", fingerprintSha256: CHANGED,
  });
  const value = refused.ok ? refused.value : undefined;
  expect(value).toMatchObject({ outcome: "refused", code: "clone_host_key_changed" });
});

it("reports a known_hosts write failure without trusting the key, and the clone stays retryable", async () => {
  const ssh = plan("git@readonly.example.invalid:keywrite/parser.git");
  const first = await cloned(ssh);
  expect(first.result.outcome).toBe("hostKeyRequired");
  if (first.result.outcome !== "hostKeyRequired") return;
  const { report } = first.result;
  const refused = await mock.acceptHostKey({
    environment: report.environment, host: report.host, port: report.port,
    keyType: report.keys[0]?.keyType ?? "", fingerprintSha256: report.keys[0]?.fingerprintSha256 ?? "",
  });
  const value = refused.ok ? refused.value : undefined;
  expect(value).toMatchObject({ outcome: "refused", code: "clone_host_key_write_failed" });
  // Nothing was trusted, so cloning the same source again asks for the key again and writes no tab.
  const again = await cloned(ssh);
  expect(again.result.outcome).toBe("hostKeyRequired");
  expect((await mock.listWorktrees("mock-1")).ok).toBe(false);
});

it("refuses a fingerprint the server does not present", async () => {
  const refused = await mock.acceptHostKey({
    environment: { kind: "native" }, host: "git.example.invalid", port: 22,
    keyType: "ssh-ed25519", fingerprintSha256: "SHA256:not-the-key-you-saw",
  });
  const value: AcceptHostKeyDto | undefined = refused.ok ? refused.value : undefined;
  expect(value).toMatchObject({ outcome: "refused", code: "clone_host_key_fingerprint_mismatch" });
});

it("refuses an acceptance whose key type is not the one the server presents", async () => {
  // The screen shows ED25519 for this key: an acceptance claiming another type is not the key the server presented,
  // so the mock refuses it exactly as the backend refuses a (key type, fingerprint) pair it did not present.
  const refused = await mock.acceptHostKey({
    environment: { kind: "native" }, host: "git.example.invalid", port: 22,
    keyType: "ssh-rsa", fingerprintSha256: FINGERPRINT,
  });
  const value: AcceptHostKeyDto | undefined = refused.ok ? refused.value : undefined;
  expect(value).toMatchObject({ outcome: "refused", code: "clone_host_key_fingerprint_mismatch" });
  // The same key with the type the server presents is still written, so the refusal is about the key type.
  expect(await mock.acceptHostKey({
    environment: { kind: "native" }, host: "git.example.invalid", port: 22,
    keyType: "ssh-ed25519", fingerprintSha256: FINGERPRINT,
  })).toEqual({ ok: true, value: { outcome: "written", path: expect.anything() } });
});

it("keeps every input of a refused clone and its typed failure", async () => {
  const auth = await cloned(plan("https://git.example.invalid/auth/parser.git"));
  expect(auth.result).toMatchObject({
    outcome: "failed", code: "clone_authentication_failed", plan: { folder: "parser" },
    destination: { display: "/demo/dev/parser" }, disk: { state: "nothing" },
  });
  const notFound = await cloned(plan("https://git.example.invalid/notfound/parser.git"));
  expect(notFound.result).toMatchObject({ outcome: "failed", code: "clone_repository_not_found" });
  // The board's third demo failure: the destination environment cannot reach the host.
  const network = await cloned(plan("https://git.example.invalid/network/parser.git"));
  expect(network.result).toMatchObject({
    outcome: "failed", code: "clone_network_unreachable", destination: { display: "/demo/dev/parser" },
    disk: { state: "nothing" },
  });
});

it("stops a running clone and reports what it left at the destination", async () => {
  const events: CloneEventDto[] = [];
  let resolve: (result: CloneFinalDto) => void = () => undefined;
  const stopped = new Promise<CloneFinalDto>((done) => { resolve = done; });
  const started = await mock.clone(plan("https://git.example.invalid/slow/parser.git"), (event) => {
    events.push(event);
    if (event.event === "finished") resolve(event.result);
  });
  if (!started.ok) throw new Error(started.error.code);
  // The run is still going: only output and a phase so far.
  await new Promise((done) => setTimeout(done, 250));
  expect(events.some((event) => event.event === "phase")).toBe(true);
  expect(events.some((event) => event.event === "finished")).toBe(false);

  expect(await mock.cancelClone(started.value.operationId)).toEqual({ ok: true, value: undefined });
  expect(await stopped).toMatchObject({
    outcome: "cancelled", disk: { state: "nothing" }, plan: { folder: "parser" },
  });
  expect(events.filter((event) => event.event === "finished")).toHaveLength(1);
  // Stopping it twice names a clone that is no longer running.
  expect(await mock.cancelClone(started.value.operationId))
    .toMatchObject({ ok: false, error: { code: "unknown_operation" } });
});
