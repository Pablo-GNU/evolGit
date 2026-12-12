import type { HostKeyReportDto, IpcError, SshKeyDto } from "../ipc/types";
import type { AcceptHostKeyRequest } from "../ipc/client";
import type { CloneItem } from "./clone-dialog";
import { environmentLabel } from "./environments";
import { errorMessage } from "./messages";

// The host-key confirmation of design/evolgit-desktop/01-workbench.html (#clone-host-key-dialog) and its changed-key
// state, from the report the clone's final event carries (T5, T7): host, port, the key the server presents and the
// environment whose known_hosts an acceptance writes. The report is the only input; nothing here retries or writes.

export interface HostKeyFact {
  label: string;
  value: string;
  // The fingerprint as the board draws it, in a mono code.
  mono?: boolean;
}

export interface HostKeyView {
  changed: boolean;
  title: "Confirm host key" | "Host key changed";
  facts: HostKeyFact[];
  copy: string;
  writeTitle: "If you accept" | null;
  write: string;
  status: CloneItem;
  announcement: string;
  acceptLabel: string;
  // Only an unknown key can be accepted, and only when the report named the key to accept.
  canAccept: boolean;
  // The one key the screen shows; the request carries exactly this key, never one the UI made up.
  key?: SshKeyDto;
}

// How the board names a key type: `ssh-ed25519` is ED25519 and `ssh-rsa` is RSA.
export function algorithmName(keyType: string): string {
  const type = keyType.toLowerCase();
  if (type.includes("ed25519")) return "ED25519";
  if (type === "ssh-rsa" || type.startsWith("rsa-sha2-")) return "RSA";
  if (type.startsWith("ecdsa-") || type.startsWith("sk-ecdsa-")) return "ECDSA";
  if (type.startsWith("ssh-dss")) return "DSA";
  return keyType.replace(/^ssh-/, "").toUpperCase();
}

// Every text of the dialog, from the report alone. `fallbackLabel` names the destination environment when the report
// has no known_hosts path to read it from (a native environment does not say on which OS it runs); `environment` is
// the destination environment that received the key and whose known_hosts a first-time acceptance appends to.
export function hostKeyView(report: HostKeyReportDto, fallbackLabel?: string): HostKeyView {
  const label = report.environment.kind === "native" && report.knownHosts === undefined && fallbackLabel !== undefined
    ? fallbackLabel
    : environmentLabel(report.environment, report.knownHosts?.display ?? "");
  const key = report.keys[0];
  const changed = report.state === "changed";
  const host = `${report.host}:${report.port}`;
  const facts: HostKeyFact[] = [
    { label: "Host", value: report.host },
    { label: "Port", value: String(report.port) },
  ];
  if (key) {
    facts.push({ label: "Key algorithm", value: algorithmName(key.keyType) });
    facts.push({ label: "SHA-256 fingerprint", value: key.fingerprintSha256, mono: true });
  }
  facts.push({ label: "Environment", value: label });
  const canAccept = !changed && report.state === "unknown" && key !== undefined;
  return {
    changed,
    title: changed ? "Host key changed" : "Confirm host key",
    facts,
    copy: changed
      ? `This key differs from the one ${label} already stores for ${report.host} · EvolGit will not accept a changed key.`
      : `${label} does not know this host key · Compare the fingerprint with the server before you accept.`,
    writeTitle: changed ? null : "If you accept",
    write: changed
      ? `The stored known_hosts entry for ${host} stays untouched.`
      : `Accepting adds this key to the known_hosts file of ${label}. Nothing is trusted before you accept.`,
    status: changed
      ? { symbol: "alert", message: "Nothing is written for a changed key · Check with the server administrator." }
      : { symbol: "info", message: "Accept only if the fingerprint matches the server you expect." },
    announcement: changed
      ? `The host key for ${host} changed · Only Reject is available.`
      : `Confirm the host key for ${host} · Reject keeps the key untrusted.`,
    acceptLabel: "Accept and retry",
    canAccept,
    ...(canAccept && key !== undefined && { key }),
  };
}
// The acceptance's arguments: the report's own host, port, environment and first key, unchanged. A changed key has no
// request at all, so no route of this dialog can write it.
export function hostKeyRequest(report: HostKeyReportDto): AcceptHostKeyRequest | undefined {
  const key = report.keys[0];
  if (report.state !== "unknown" || key === undefined) return undefined;
  return {
    environment: report.environment,
    host: report.host,
    port: report.port,
    keyType: key.keyType,
    fingerprintSha256: key.fingerprintSha256,
  };
}

// A refused acceptance is reported in the Clone dialog's own result line (T11): the key is not trusted and the clone
// stays retryable. The IPC's words for the code are the actionable half.
export function hostKeyAcceptFailure(error: IpcError): CloneItem[] {
  const message = errorMessage(error);
  // A known code's hint says what to do; an unknown one keeps the IPC's own detail instead of losing it.
  const detail = message.hint ?? message.detail;
  return [
    { symbol: "alert", message: message.title },
    ...(detail ? [{ symbol: "info" as const, message: detail }] : []),
  ];
}
