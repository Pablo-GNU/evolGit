import { expect, it } from "vitest";
import hostKeyFixture from "../../../src-tauri/tests/fixtures/ipc/host-key-report.json";
import { parseHostKeyReportDto } from "../ipc/guards";
import type { HostKeyReportDto } from "../ipc/types";
import { algorithmName, hostKeyAcceptFailure, hostKeyRequest, hostKeyView } from "./host-key-dialog";

const [unknown, changed] = Array.from(hostKeyFixture as unknown[], parseHostKeyReportDto);
const fingerprint = "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n";
const rsa = (report: HostKeyReportDto): HostKeyReportDto =>
  ({ ...report, keys: report.keys.filter((key) => key.keyType === "ssh-rsa") });

it("shows the key the server presents, the destination environment and what accepting writes", () => {
  const view = hostKeyView(unknown!);
  expect(view.changed).toBe(false);
  expect(view.title).toBe("Confirm host key");
  expect(view).toHaveProperty("writeTitle", "If you accept");
  expect(view.facts).toEqual([
    { label: "Host", value: "git.example.invalid" },
    { label: "Port", value: "2222" },
    { label: "Key algorithm", value: "ED25519" },
    { label: "SHA-256 fingerprint", value: fingerprint, mono: true },
    { label: "Environment", value: "Linux" },
  ]);
  expect(view.copy).toBe("Linux does not know this host key · Compare the fingerprint with the server before you accept.");
  expect(view.write)
    .toBe("Accepting adds this key to the known_hosts file of Linux. Nothing is trusted before you accept.");
  expect(view.status).toEqual({ symbol: "info", message: "Accept only if the fingerprint matches the server you expect." });
  expect(view.announcement).toBe("Confirm the host key for git.example.invalid:2222 · Reject keeps the key untrusted.");
  expect(view.acceptLabel).toBe("Accept and retry");
  expect(view.canAccept).toBe(true);
  // The one key shown is the one an acceptance carries, never a fingerprint typed or remade by the UI.
  expect(view.key).toEqual(unknown!.keys[0]);
});

it("shows a changed key without any way to accept it", () => {
  const report = rsa(changed!);
  const view = hostKeyView(report);
  expect(view.changed).toBe(true);
  expect(view.title).toBe("Host key changed");
  expect(view).toHaveProperty("writeTitle", null);
  expect(view.facts).toEqual([
    { label: "Host", value: "git.example.invalid" },
    { label: "Port", value: "2222" },
    { label: "Key algorithm", value: "RSA" },
    { label: "SHA-256 fingerprint", value: report.keys[0]!.fingerprintSha256, mono: true },
    { label: "Environment", value: "WSL · Debian" },
  ]);
  expect(view.copy)
    .toBe("This key differs from the one WSL · Debian already stores for git.example.invalid · EvolGit will not accept a changed key.");
  expect(view.write).toBe("The stored known_hosts entry for git.example.invalid:2222 stays untouched.");
  expect(view.status).toEqual({
    symbol: "alert", message: "Nothing is written for a changed key · Check with the server administrator.",
  });
  expect(view.announcement).toBe("The host key for git.example.invalid:2222 changed · Only Reject is available.");
  expect([view.canAccept, view.key]).toEqual([false, undefined]);
  // A changed key is never accepted, even if a caller asks for the request directly.
  expect(hostKeyRequest(report)).toBeUndefined();
});

it("names a native environment from the destination when the report carries no known_hosts path", () => {
  const { knownHosts: _knownHosts, ...withoutPath } = unknown!;
  expect(hostKeyView(withoutPath, "Linux").facts.at(-1)).toEqual({ label: "Environment", value: "Linux" });
  // With nothing to read, the report's own path-less native answer keeps the app's existing wording.
  expect(hostKeyView(withoutPath).facts.at(-1)).toEqual({ label: "Environment", value: "Windows" });
});

it("carries exactly the key the report presented in the environment it named", () => {  expect(hostKeyRequest(unknown!)).toEqual({
    environment: unknown!.environment, host: "git.example.invalid", port: 2222,
    keyType: "ssh-ed25519", fingerprintSha256: fingerprint,
  });
  // Nothing to accept when the report has no key at all.
  expect(hostKeyRequest({ ...unknown!, keys: [] })).toBeUndefined();
  expect(hostKeyView({ ...unknown!, keys: [] }).canAccept).toBe(false);
});

it("shows and accepts only the first of the two fixture keys", () => {
  expect(unknown!.keys.length).toBe(2);
  const [first, second] = unknown!.keys;
  expect([...new Set(JSON.stringify(hostKeyView(unknown!)).match(/SHA256:[A-Za-z0-9+/]{43}/g))])
    .toEqual([first!.fingerprintSha256]);
  expect(JSON.stringify(hostKeyView(unknown!))).not.toContain(second!.fingerprintSha256);
  expect(hostKeyRequest(unknown!)).toEqual({ environment: unknown!.environment, host: unknown!.host,
    port: unknown!.port, keyType: first!.keyType, fingerprintSha256: first!.fingerprintSha256 });
  expect(hostKeyRequest(changed!)).toBeUndefined();
});

it("names a key type the way the board does and reports a refused write in the Clone dialog's words", () => {
  expect(algorithmName("ssh-ed25519")).toBe("ED25519");
  expect(algorithmName("rsa-sha2-512")).toBe("RSA");
  expect(algorithmName("ssh-rsa")).toBe("RSA");
  expect(algorithmName("ecdsa-sha2-nistp256")).toBe("ECDSA");
  expect(algorithmName("sk-ssh-ed25519@openssh.com")).toBe("ED25519");
  expect(algorithmName("ssh-xmss@openssh.com")).toBe("XMSS@OPENSSH.COM");

  expect(hostKeyAcceptFailure({
    code: "clone_host_key_write_failed",
    message: "known_hosts could not be written: Permission denied",
  })).toEqual([
    { symbol: "alert", message: "The host key could not be saved" },
    {
      symbol: "info",
      message: "known_hosts in this environment could not be written, so the key is not trusted and nothing was cloned. "
        + "Check the file's permissions, then accept the key again.",
    },
  ]);
  // An unknown failure keeps the IPC's own detail instead of dropping it.
  expect(hostKeyAcceptFailure({ code: "internal_error", message: "Unexpected IPC failure" })).toEqual([
    { symbol: "alert", message: "Unexpected error" },
    { symbol: "info", message: "Unexpected IPC failure" },
  ]);
});
