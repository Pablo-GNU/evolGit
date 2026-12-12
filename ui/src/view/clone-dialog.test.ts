import { expect, it } from "vitest";
import hostKeyFixture from "../../../src-tauri/tests/fixtures/ipc/host-key-report.json";
import repositoryFixture from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import { parseHostKeyReportDto, parseRepositoryDto } from "../ipc/guards";
import type {
  CloneFailureCode, CloneFinalDto, CloneInputsDto, DestinationAfterDto, EnvironmentEntryDto, LocationCheckDto, PathDto,
} from "../ipc/types";
import {
  credentialLine, destinationParts, destinationView, disabledEnvironment, milestoneOf, parseCloneSource, phaseCaption,
  progressOf, resultView, sourceFacts, sourceStatus, type CloneResultView, type DestinationInput,
} from "./clone-dialog";

const path = (display: string): PathDto => ({ display, raw: btoa(display) });
const host = (name: string): EnvironmentEntryDto =>
  ({ name, kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false });
const distro = (name: string, enabled: boolean): EnvironmentEntryDto =>
  ({ name, kind: "wsl", state: "running", isDefault: false, enabled, toolOwned: false });
const environments = (hostName = "Windows"): EnvironmentEntryDto[] => [
  host(hostName), distro("Debian", true), distro("Ubuntu-24.04", false),
];

const check = (state: LocationCheckDto["state"], extra: Partial<LocationCheckDto> = {}): LocationCheckDto => ({
  state, environment: { kind: "native" }, ...extra,
});

const input = (extra: Partial<DestinationInput> = {}): DestinationInput => ({
  typed: "C:\\dev\\clone-target",
  ...(extra as object),
  source: parseCloneSource("https://git.example.test/owner/clone-target.git"),
  ...extra,
});

// The board's own four URL forms, from tests/design/specs/workbench-clone.spec.mjs.
const forms: [string, string, string, string][] = [
  ["https://git.example.test/owner/sample.git", "git.example.test", "sample", "HTTPS"],
  ["git@git.example.test:owner/sample.git", "git.example.test", "sample", "SSH"],
  ["ssh://git.example.test:2222/owner/sample.git", "git.example.test:2222", "sample", "SSH"],
  ["http://git.example.test/owner/sample.git", "git.example.test", "sample", "HTTP"],
];

it("reads the board's four repository URL forms into Host, Owner / repository and Transport", () => {
  for (const [typed, host, name, transport] of forms) {
    const source = parseCloneSource(typed);
    expect(source.error).toBeUndefined();
    expect([source.host, source.name, source.transport]).toEqual([host, name, transport]);
    expect(sourceFacts(source)).toEqual([
      { label: "Host", value: host },
      { label: "Owner / repository", value: `owner/${name}` },
      { label: "Transport", value: transport },
    ]);
    expect(sourceStatus(source, typed)).toEqual(
      transport === "HTTP" ? { symbol: "alert", message: "Unencrypted connection · HTTP" } : { symbol: "check", message: "Repository URL recognized." },
    );
  }
});

it("refuses a source it cannot read with the board's own words, and says nothing while the field is empty", () => {
  const cases: [string, string][] = [
    ["", "Enter a repository URL."],
    ["not a repository URL", "A repository URL cannot contain spaces."],
    ["ftp://git.example.test/owner/sample.git", "Use an HTTPS, HTTP or SSH repository URL."],
    ["https://git.example.test/owner", "Include the owner and repository name."],
    ["https://git.example.test/owner/sample/sub.git", "Include the owner and repository name."],
    ["https://git@git.example.test/owner/sample.git", "Enter a valid repository URL."],
    ["https://user:secret@git.example.test/owner/sample.git", "Enter a valid repository URL."],
  ];
  for (const [typed, message] of cases) {
    const source = parseCloneSource(typed);
    expect([typed, source.error]).toEqual([typed, message]);
    expect(sourceFacts(source)).toEqual([]);
    // An empty field informs, a typed one warns: the board's two symbols.
    expect(sourceStatus(source, typed).symbol).toBe(typed.trim() ? "alert" : "info");
    expect(sourceStatus(source, typed).message).toBe(message);
  }
});

it("splits a destination into the folder Git runs in and the one folder it creates there", () => {
  expect(destinationParts("C:\\dev\\clone-target", { kind: "native" })).toEqual({
    resolved: "C:\\dev\\clone-target", parent: "C:\\dev", folder: "clone-target", sep: "\\", absolute: true,
  });
  expect(destinationParts("  /home/user/dev/clone-target  ", { kind: "native" })).toEqual({
    resolved: "/home/user/dev/clone-target", parent: "/home/user/dev", folder: "clone-target", sep: "/", absolute: true,
  });
  // A distribution's destination is named the way its agent reaches it: through the distribution's UNC share.
  expect(destinationParts("/home/u/clone-target", { kind: "wsl", distro: "Debian" })).toEqual({
    resolved: "\\\\wsl.localhost\\Debian\\home\\u\\clone-target",
    parent: "\\\\wsl.localhost\\Debian\\home\\u", folder: "clone-target", sep: "\\", absolute: true,
  });
  const unc = destinationParts("\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\mine", { kind: "native" });
  expect([unc.resolved, unc.parent, unc.folder, unc.sep]).toEqual([
    "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\mine", "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u", "mine", "\\",
  ]);
  // A trailing separator, a relative path and a bare drive name the destination without a folder name.
  const trailing = destinationParts("C:\\dev\\", { kind: "native" });
  expect([trailing.resolved, trailing.folder]).toEqual(["C:\\dev\\", undefined]);
  expect(destinationParts("clone-target", { kind: "native" })).toMatchObject({ absolute: false });
  expect(destinationParts("C:\\", { kind: "native" }).folder).toBeUndefined();
  expect(destinationParts("C:\\", { kind: "native" }).absolute).toBe(true);
});

it("refuses a non-empty Windows destination even when it is not a repository", () => {
  const occupied = { ...check("notARepository"), destinationNotEmpty: true };
  expect(destinationView(input({ typed: "C:\\Users\\user\\evolgit-t16\\notempty", check: occupied })))
    .toMatchObject({
      items: [{ symbol: "alert", message: "Folder exists and is not empty · Nothing is overwritten." }],
      enabled: false, label: "Clone", alreadyCloned: false,
    });
});

it("speaks every destination state of the board, and only enables a clone it can describe", () => {
  const ready = destinationView(input({ check: check("notARepository") }));
  expect(ready.items).toEqual([{ symbol: "check", message: "Destination available." }]);
  expect([ready.enabled, ready.label, ready.alreadyCloned]).toEqual([true, "Clone", false]);

  // A destination that already holds the clone of the source URL is the board's "Already cloned here", and its button
  // reads Open: submitting it opens that clone instead of cloning over it (T14).
  const cloned = destinationView(input({ check: check("alreadyCloned", { root: path("C:\\dev\\clone-target") }) }));
  expect(cloned).toMatchObject({
    items: [{ symbol: "check", message: "Already cloned here" }], enabled: true, label: "Open", alreadyCloned: true,
  });
  // Even after a failure of this source, the clone that is there is offered as Open and never as Try again.
  expect(destinationView(input({ check: check("alreadyCloned"), retry: true }))).toMatchObject({
    label: "Open", alreadyCloned: true,
  });
  // The slow-path note belongs to the destination whatever the state says.
  expect(destinationView(input({
    typed: "/mnt/c/src/clone-target", check: check("alreadyCloned", { warnings: [{ code: "slow_windows_mount" }] }),
  })).items.map((item) => item.message)).toEqual([
    "Already cloned here", "Slow path · WSL access to mounted Windows drives can be slower.",
  ]);

  // A folder that is a repository (or inside one) is not overwritten, as the board refuses its own matches.
  for (const state of ["ready", "alreadyOpen", "worktree", "subfolder"] as const) {
    expect(destinationView(input({ check: check(state) }))).toMatchObject({
      items: [{ symbol: "alert", message: "Folder exists and is not empty · Nothing is overwritten." }], enabled: false,
    });
  }

  const created = destinationView(input({ check: check("missingFolder"), parentCheck: check("missingFolder") }));
  expect(created.items).toEqual([{ symbol: "info", message: "Parent folder is missing · It will be created." }]);
  expect(created.enabled).toBe(true);

  const parent = destinationView(input({ check: check("missingFolder"), parentCheck: check("notARepository") }));
  expect(parent.items).toEqual([{ symbol: "check", message: "Destination available." }]);

  const disabled = destinationView(input({ check: check("distributionNotEnabled", { environment: { kind: "wsl", distro: "Ubuntu-24.04" } }) }));
  expect(disabled.items).toEqual([{ symbol: "alert", message: "WSL · Ubuntu-24.04 is not enabled.", settings: true }]);
  expect(disabled.enabled).toBe(false);

  const slow = destinationView(input({
    typed: "/mnt/c/src/clone-target", check: check("notARepository", { warnings: [{ code: "slow_windows_mount" }] }),
  }));
  expect(slow.items.map((item) => item.message)).toEqual([
    "Destination available.", "Slow path · WSL access to mounted Windows drives can be slower.",
  ]);

  expect(destinationView(input({ typed: "" })).items).toEqual([{ symbol: "info", message: "Choose a destination folder." }]);
  expect(destinationView(input({ typed: "C:\\dev\\inva<lid" })).items).toEqual([
    { symbol: "alert", message: "Enter an absolute Windows path without invalid characters." },
  ]);
  const posix = destinationView(input({ typed: "relative/folder", environment: { kind: "wsl", distro: "Debian" } }));
  expect(posix.items).toEqual([{ symbol: "alert", message: "Enter a WSL path starting with / or ~/." }]);

  // A check in flight has answered nothing yet, and a refusal is reported in its own words.
  expect(destinationView(input({ pending: true }))).toMatchObject({ items: [], enabled: false });
  expect(destinationView(input({ failure: "Invalid path" }))).toMatchObject({
    items: [{ symbol: "alert", message: "Invalid path" }], enabled: false,
  });
  // A destination is not enough: the source has to be one too.
  expect(destinationView(input({ check: check("notARepository"), source: parseCloneSource("") })))
    .toMatchObject({ enabled: false, label: "Clone" });
  // After a failure the same button says what it does.
  expect(destinationView(input({ check: check("notARepository"), retry: true })).label).toBe("Try again");
});

it("names the environment whose keys and credentials a clone uses, and the one that is not enabled", () => {
  expect(credentialLine({ kind: "native" }, "C:\\dev\\clone-target")).toBe("Uses the SSH keys and credentials of Windows");
  expect(credentialLine({ kind: "native" }, "/home/user/dev/clone-target")).toBe("Uses the SSH keys and credentials of Linux");
  expect(credentialLine({ kind: "wsl", distro: "Debian" }, "/home/u/clone-target"))
    .toBe("Uses the SSH keys and credentials of WSL · Debian");
  expect(credentialLine(undefined, "")).toBeUndefined();

  expect(disabledEnvironment({ kind: "wsl", distro: "Ubuntu-24.04" }, environments())).toBe("WSL · Ubuntu-24.04");
  expect(disabledEnvironment({ kind: "wsl", distro: "Debian" }, environments())).toBeUndefined();
  expect(disabledEnvironment({ kind: "native" }, environments())).toBeUndefined();
  // Nothing listed: nothing says a distribution is not enabled, so no note is invented.
  expect(disabledEnvironment({ kind: "wsl", distro: "Ubuntu-24.04" }, undefined)).toBeUndefined();
});

it("turns Git's phases into the board's caption, milestones and one rising meter", () => {
  expect(phaseCaption("counting", 100, 120, 120)).toBe("Counting objects · 100% · 120 / 120");
  expect(phaseCaption("receiving", 42, 42, 100)).toBe("Receiving objects · 42% · 42 / 100");
  expect(phaseCaption("receiving", 42)).toBe("Receiving objects · 42%");
  expect(milestoneOf("resolvingDeltas")).toBe("Resolving deltas");
  // One meter for the whole clone: each phase is a slice of it, so the value never goes back.
  const values = [progressOf("counting", 100), progressOf("receiving", 42), progressOf("receiving", 100),
    progressOf("resolvingDeltas", 100), progressOf("updatingFiles", 100)];
  expect(values[0]).toBe(20);
  expect(values.at(-1)).toBe(100);
  expect(values.every((value, index) => index === 0 || value > values[index - 1]!)).toBe(true);
  expect(progressOf("receiving", 0)).toBe(40);
});

it("reports what a finished clone did with the board's texts, keeping the inputs it ran with", () => {
  const source = parseCloneSource("https://git.example.test/owner/sample.git");
  const cloned = resultView({
    outcome: "cloned", repository: parseRepositoryDto(repositoryFixture), destination: path("/repo/sample"),
  }, source);
  expect(cloned).toMatchObject({ kind: "cloned", feedback: "Cloned main to /repo/sample" });

  const failed = (code: CloneFailureCode, message = ""): CloneFinalDto => ({
    outcome: "failed", code, output: { stdout: "", stderr: message, truncated: false },
    plan: { parent: "C:\\dev", folder: "clone-target", url: "https://git.example.test/owner/clone-target.git" },
    destination: path("C:\\dev\\clone-target"), disk: { state: "nothing" },
  });
  expect(resultView(failed("clone_authentication_failed"), source)).toMatchObject({
    kind: "failed", items: [{ symbol: "alert", message: "Authentication failed for git.example.test", link: "Check account in Settings" }],
  });
  expect(resultView(failed("clone_network_unreachable"), source)).toMatchObject({
    items: [{ symbol: "alert", message: "Network unreachable. Check your connection, then try again." }],
  });
  expect(resultView(failed("clone_repository_not_found"), parseCloneSource("https://github.com/owner/repo.git"))).toEqual({
    kind: "failed", retry: true,
    items: [{ symbol: "alert", message: "Repository not found or no access. Check the URL or select another repository.", link: "Check account in Settings" }],
  });
  expect(resultView(failed("clone_repository_not_found"), source)).toEqual({
    kind: "failed", retry: true,
    items: [{ symbol: "alert", message: "Repository not found or no access. Check the URL or select another repository." }],
  });
  expect(resultView(failed("clone_destination_not_empty"), source)).toMatchObject({
    items: [{ symbol: "alert", message: "Folder exists and is not empty · Nothing is overwritten." }],
  });
  // A kind the board does not draw is reported from the IPC's own words, never invented.
  expect(resultView(failed("clone_failed", "Permission denied"), source)).toMatchObject({
    items: [{ symbol: "alert", message: "The clone could not be made" }, { symbol: "info", message: "Permission denied" }],
  });
  expect(resultView(failed("clone_failed"), source)).toMatchObject({ kind: "failed", retry: true });
});

it("says what a stopped clone left at the destination, and never denies a clone that finished", () => {
  const source = parseCloneSource("https://git.example.test/owner/sample.git");
  const inputs: Omit<CloneInputsDto, "disk"> = {
    plan: { parent: "C:\\dev", folder: "sample", url: "https://git.example.test/owner/sample.git" },
    destination: path("C:\\dev\\sample"),
  };
  const stopped = (disk: DestinationAfterDto, outcome: "cancelled" | "cancelIncomplete") =>
    resultView({ outcome, ...inputs, disk }, source);
  // A stop always answers with a result line, never with a repository.
  const items = (view: CloneResultView) => (view.kind === "cloned" ? [] : view.items);

  expect(stopped({ state: "nothing" }, "cancelled")).toMatchObject({
    kind: "stopped",
    items: [{ symbol: "info", message: "Clone stopped" }, { symbol: "info", message: "Nothing was left at C:\\dev\\sample." }],
  });
  expect(items(stopped({ state: "emptyDirectory" }, "cancelled"))).toMatchObject([
    { symbol: "info", message: "Clone stopped" }, { symbol: "info", message: "An empty folder was left at C:\\dev\\sample." },
  ]);
  expect(items(stopped({ state: "partial", entries: 3, cleanupError: "Permission denied" }, "cancelled"))).toMatchObject([
    { symbol: "info", message: "Clone stopped" },
    { symbol: "alert", message: "3 entries were left at C:\\dev\\sample · Permission denied" },
  ]);
  // A stop that could not end the whole process tree says the destination can still change.
  expect(items(stopped({ state: "partial", entries: 1, cleanupError: "busy" }, "cancelIncomplete"))).toMatchObject([
    { symbol: "info", message: "Clone stopped" },
    { symbol: "alert", message: "1 entry was left at C:\\dev\\sample · busy" },
    { symbol: "alert", message: "Part of the clone may still be running, so C:\\dev\\sample can still change." },
  ]);

  // The clone ran and wrote the repository; only opening it failed. The result must not deny the clone.
  const opened = resultView({
    outcome: "error", code: "not_a_repository",
    message: "The clone finished, but the repository could not be opened: the folder is not a Git repository",
  }, source);
  expect(opened.kind).toBe("error");
  expect(opened.kind === "error" && opened.items.map((item) => item.message)).toEqual([
    "Not a Git repository", "The clone finished, but the repository could not be opened: the folder is not a Git repository",
  ]);
  expect(JSON.stringify(opened)).not.toMatch(/[Nn]othing was cloned/);
  // A refusal that ran nothing keeps the IPC's own words beside the title.
  expect(resultView({ outcome: "error", code: "clone_busy", message: "Another clone into this destination is still running" }, source))
    .toMatchObject({
      kind: "error",
      items: [
        { symbol: "alert", message: "A clone into this folder is already running" },
        { symbol: "info", message: "Another clone into this destination is still running" },
      ],
    });
});

it.each([
  ["hostKeyRequired", 0, "The host key for git.example.invalid:2222 is not known by Linux."],
  ["hostKeyChanged", 1, "The host key for git.example.invalid:2222 has changed since WSL · Debian last trusted it."],
] as const)("hands %s to the confirmation and explains the clone result", (outcome, index, message) => {
  const source = parseCloneSource("git@git.example.test:owner/sample.git");
  const report = parseHostKeyReportDto((hostKeyFixture as unknown[])[index]);
  const view = resultView({ outcome, report } as CloneFinalDto, source);
  expect(view.kind).toBe("hostKey");
  expect(view.kind === "hostKey" && view.items).toEqual([{ symbol: "alert", message }]);
  expect(view.kind === "hostKey" && view.report).toBe(report);
});
