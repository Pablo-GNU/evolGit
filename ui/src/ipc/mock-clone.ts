// Mock clone runs (build:mock / dev:mock only): the events a real clone sends, on timers, so the Clone dialog and
// the host-key confirmation can be exercised without Git. The scenario is chosen by the source URL's first path
// segment: `/ok/` (the default), `/hostkey/`, `/changedkey/`, `/keywrite/` (the key cannot be written), `/auth/`,
// `/network/`, `/notfound/` and `/slow/` (waits for Stop). A host key accepted in the confirmation is remembered, so
// retrying an SSH URL that reported an unknown key clones.
import type { AcceptHostKeyDto, CloneEventDto, CloneFailureCode, CloneFinalDto, ClonePlanDto, CloneStartedDto, HostKeyReportDto, IpcError, PathDto, RepositoryDto } from "./types";
import type { AcceptHostKeyRequest } from "./client";

export const cloneKinds = ["ok", "hostkey", "changedkey", "keywrite", "auth", "network", "notfound", "slow"] as const;
export type CloneKind = (typeof cloneKinds)[number];

// The fingerprint the mock's stand-in server presents, and the one the confirmation shows.
const FINGERPRINT = "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n";
const CHANGED_FINGERPRINT = "SHA256:9zY8xW7vU6tS5rQ4pO3nM2lK1jI0hG9fE8dC7bA6zY5";
const KNOWN_HOSTS = "/home/demo/.ssh/known_hosts";
// The mock host whose known_hosts cannot be written: the acceptance reports a write failure and trusts nothing.
const READ_ONLY_HOST = "readonly.example.invalid";

export interface MockCloneTools {
  // A path as the mock shows it.
  path: (display: string) => PathDto;
  // The pinned IpcError of a code, so a refusal here reads like the real one.
  errorFor: (code: string) => IpcError;
  // Opens the clone in the mock's own registry, so a tab appears and the Recent list keeps it.
  openCloned: (root: string) => RepositoryDto;
}

// The scenario the URL selects: its first path segment when it is one of the names, else `ok`.
// Both URL forms are read: `scheme://host/segment/…` and `[user@]host:segment/…`.
export function cloneKindOf(url: string): CloneKind {
  const text = url.trim();
  const segment = /^[a-z+]+:\/\/[^/]+\/([^/]+)/i.exec(text)?.[1] ?? /^[^@/:]+@[^:/]+:([^/]+)/.exec(text)?.[1];
  const kind = segment?.toLowerCase();
  return cloneKinds.find((known) => known === kind) ?? "ok";
}

// The host and port an SSH URL names, as the confirmation shows them; nothing for another transport.
export function sshHostOf(url: string): { host: string; port: number } | undefined {
  const scheme = /^ssh:\/\/(?:[^@/]+@)?([^/:]+)(?::(\d+))?\/?/i.exec(url.trim());
  if (scheme?.[1]) return { host: scheme[1], port: Number(scheme[2] ?? 22) };
  const scp = /^[^@/:]+@([^:/]+):/.exec(url.trim());
  if (scp?.[1]) return { host: scp[1], port: 22 };
  return undefined;
}

function report(state: "unknown" | "changed", host: string, port: number, tools: MockCloneTools): HostKeyReportDto {
  // The board draws ED25519 for a first-time key and RSA for the changed one; the report names the key it presents.
  const key = state === "changed"
    ? { keyType: "ssh-rsa", fingerprintSha256: CHANGED_FINGERPRINT }
    : { keyType: "ssh-ed25519", fingerprintSha256: FINGERPRINT };
  return {
    host,
    port,
    user: "git",
    state,
    keys: [key],
    environment: { kind: "native" },
    knownHosts: tools.path(KNOWN_HOSTS),
  };
}

// The host keys the confirmation accepted in this session, by `host:port`.
const accepted = new Set<string>();

// The key type and fingerprint each stand-in server key presents: an acceptance carries both, and only the pair the
// server presents is written (the backend refuses a pair it did not present, never a fingerprint alone).
const PRESENTED_KEY_TYPES: Record<string, string> = {
  [FINGERPRINT]: "ssh-ed25519",
  [CHANGED_FINGERPRINT]: "ssh-rsa",
};

// Tests: forgets what was accepted, so each test starts from the mock's own scenarios.
export function resetMockClone(): void {
  accepted.clear();
  running.clear();
}

const STEP_MS = 70;
let operations = 0;
interface Run {
  onEvent: (event: CloneEventDto) => void;
  timers: ReturnType<typeof setTimeout>[];
  plan: ClonePlanDto;
  destination: PathDto;
}
const running = new Map<string, Run>();

// A run Git refused, with the pinned sentence of its code above Git's own output.
function failed(code: CloneFailureCode, plan: ClonePlanDto, destination: PathDto, errorFor: MockCloneTools["errorFor"]): CloneFinalDto {
  const error = errorFor(code);
  return {
    outcome: "failed",
    code,
    exitCode: 128,
    output: { stdout: "", stderr: `${error.message}\n`, truncated: false },
    plan,
    destination,
    disk: { state: "nothing" },
  };
}

// Starts a clone and returns its operation id; the events follow, "finished" last.
export function startMockClone(
  plan: ClonePlanDto,
  tools: MockCloneTools,
  onEvent: (event: CloneEventDto) => void,
): CloneStartedDto {
  const id = `clone-${++operations}`;
  const destination = tools.path(`${plan.parent.replace(/[\\/]+$/, "")}/${plan.folder}`);
  const host = sshHostOf(plan.url);
  const reported = cloneKindOf(plan.url);
  // A key accepted a moment ago makes the same SSH URL clone.
  const kind = reported === "hostkey" && host && accepted.has(`${host.host}:${host.port}`) ? "ok" : reported;
  const timers: ReturnType<typeof setTimeout>[] = [];
  running.set(id, { onEvent, timers, plan, destination });
  let step = 0;
  let seq = 0;
  const send = (event: () => CloneEventDto) => timers.push(setTimeout(() => {
    const sent = event();
    if (sent.event === "finished") running.delete(id);
    onEvent(sent);
  }, ++step * STEP_MS));
  const out = (text: string, stream: "stdout" | "stderr" = "stdout") => send(() => ({ event: "output", seq: seq++, stream, text }));
  const phase = (
    name: "counting" | "receiving" | "resolvingDeltas" | "updatingFiles", percent: number, done?: number, total?: number,
  ) => send(() => (done === undefined || total === undefined
    ? { event: "phase", phase: name, percent }
    : { event: "phase", phase: name, percent, done, total }));

  out(`Cloning into '${plan.folder}'...\n`);
  switch (kind) {
    case "ok":
      phase("counting", 100, 120, 120);
      phase("receiving", 42, 42, 100);
      phase("resolvingDeltas", 100);
      phase("updatingFiles", 100, 9, 9);
      send(() => ({
        event: "finished",
        result: { outcome: "cloned", repository: tools.openCloned(destination.display), destination },
      }));
      break;
    case "slow":
      phase("receiving", 10, 1, 10);
      out("Receiving objects: still going…\n", "stderr");
      // Nothing else: the run ends when Stop comes.
      break;
    case "auth":
      out("remote: Invalid username or password.\n", "stderr");
      send(() => ({ event: "finished", result: failed("clone_authentication_failed", plan, destination, tools.errorFor) }));
      break;
    case "network":
      // The board's third demo failure: Git cannot reach the host from the destination environment.
      out("fatal: unable to access the repository: Could not resolve host\n", "stderr");
      send(() => ({ event: "finished", result: failed("clone_network_unreachable", plan, destination, tools.errorFor) }));
      break;
    case "notfound":
      out("remote: Repository not found.\n", "stderr");
      send(() => ({ event: "finished", result: failed("clone_repository_not_found", plan, destination, tools.errorFor) }));
      break;
    case "hostkey":
    case "keywrite":
      send(() => ({
        event: "finished",
        result: {
          outcome: "hostKeyRequired",
          report: report("unknown", host?.host ?? "git.example.invalid", host?.port ?? 22, tools),
        },
      }));
      break;
    case "changedkey":
      send(() => ({
        event: "finished",
        result: {
          outcome: "hostKeyChanged",
          report: report("changed", host?.host ?? "git.example.invalid", host?.port ?? 22, tools),
        },
      }));
      break;
  }
  return { operationId: id };
}

// True when the clone was running and is now stopped (its "finished" event follows, with what it left).
export function cancelMockClone(operationId: string): boolean {
  const run = running.get(operationId);
  if (!run) return false;
  for (const timer of run.timers) clearTimeout(timer);
  running.delete(operationId);
  setTimeout(() => run.onEvent({
    event: "finished",
    result: { outcome: "cancelled", plan: run.plan, destination: run.destination, disk: { state: "nothing" } },
  }), STEP_MS);
  return true;
}

// The answer of the confirmation: a key that is shown is written once, a changed key is never accepted, and a pair
// of key type and fingerprint the server does not present is refused.
export function mockAcceptHostKey(request: AcceptHostKeyRequest, tools: MockCloneTools): AcceptHostKeyDto {
  const refused = (code: string): AcceptHostKeyDto => {
    const error = tools.errorFor(code);
    return { outcome: "refused", code: error.code, message: error.message };
  };
  if (request.environment.kind !== "native") return refused("clone_in_distribution_unavailable");
  const host = sshHostOf(`ssh://${request.host}:${request.port}/`);
  if (!host || host.host !== request.host || host.port !== request.port) return refused("clone_host_key_check_failed");
  const presented = PRESENTED_KEY_TYPES[request.fingerprintSha256];
  if (presented === undefined) return refused("clone_host_key_fingerprint_mismatch");
  if (presented !== request.keyType) return refused("clone_host_key_fingerprint_mismatch");
  if (request.fingerprintSha256 === CHANGED_FINGERPRINT) return refused("clone_host_key_changed");
  // This host models a known_hosts file that cannot be written: nothing is trusted, so a retry asks again.
  if (request.host === READ_ONLY_HOST) return refused("clone_host_key_write_failed");
  const key = `${request.host}:${request.port}`;
  if (accepted.has(key)) return { outcome: "alreadyKnown" };
  accepted.add(key);
  return { outcome: "written", path: tools.path(KNOWN_HOSTS) };
}
