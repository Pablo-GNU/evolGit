import type {
  CloneFailureCode, CloneFinalDto, CloneInputsDto, ClonePhaseDto, DestinationAfterDto, EnvironmentDto,
  EnvironmentEntryDto, HostKeyReportDto, LocationCheckDto, PathDto, RepositoryDto,
} from "../ipc/types";
import { environmentLabel } from "./environments";
import { errorMessage } from "./messages";
import { locatedPath, type StatusSymbol } from "./open-dialog";
import { directoryName } from "./worktrees";

// The Clone dialog of design/evolgit-desktop/01-workbench.html (#clone-repository-dialog): the board's source
// tablist with its disabled accounts source, its URL facts, the destination validation, the clone progress and the
// outcomes that keep every input. Everything here is data the IPC answers (`check_location`, `list_environments`,
// the clone's own events and result); a state the IPC cannot answer is left out rather than invented, and every
// difference from the board is recorded in the slice tracker's Log.

// One item of `#clone-source-status`, `#clone-validation` or `#clone-result`. `settings` is the board's themed
// "Enable in Settings" link (a distribution that is not enabled); `link` is another Settings link with its own words
// ("Check account in Settings").
export interface CloneItem { symbol: StatusSymbol; message: string; settings?: true; link?: string }

// ---- the source -----------------------------------------------------------------------------------------------------

export type CloneTransport = "HTTPS" | "HTTP" | "SSH";

// What a repository URL names, as the board's parseSource reads it. `error` is the board's sentence for a URL it
// cannot read; nothing else is set then.
export interface CloneSource {
  text: string;
  error?: string;
  // The host, with its port when the URL names one: "git.example.test:2222".
  host?: string;
  // "owner/repository".
  project?: string;
  // The folder name a clone creates by default.
  name?: string;
  transport?: CloneTransport;
}

const scpLike = /^[\w.-]+@([\w.-]+):(.+)$/;
const projectPart = /^[\w.-]+$/;

export function parseCloneSource(value: string): CloneSource {
  const text = value.trim();
  if (!text) return { text, error: "Enter a repository URL." };
  if (/\s/.test(text)) return { text, error: "A repository URL cannot contain spaces." };
  let host: string;
  let project: string;
  let transport: CloneTransport;
  const scp = scpLike.exec(text);
  if (scp?.[1] && scp[2] !== undefined) {
    host = scp[1].toLowerCase();
    project = scp[2];
    transport = "SSH";
  } else {
    if (!/^(?:https?|ssh):\/\//i.test(text)) return { text, error: "Use an HTTPS, HTTP or SSH repository URL." };
    let url: URL;
    try {
      url = new URL(text);
    } catch {
      return { text, error: "Check the host and port in the URL." };
    }
    // A password in the URL would be a credential in plain text, and only SSH takes a user.
    if (!url.hostname || url.password !== "" || (url.username !== "" && url.protocol !== "ssh:")) {
      return { text, error: "Enter a valid repository URL." };
    }
    host = url.host.toLowerCase();
    project = url.pathname.slice(1);
    transport = url.protocol.slice(0, -1).toUpperCase() as CloneTransport;
  }
  const parts = project.replace(/\/$/, "").replace(/\.git$/i, "").split("/");
  if (parts.length !== 2 || parts.some((part) => !projectPart.test(part) || part === "." || part === "..")) {
    return { text, error: "Include the owner and repository name." };
  }
  const [owner, name] = parts as [string, string];
  return { text, host, project: `${owner}/${name}`, name, transport };
}

// The board's `#clone-source-facts`: Host, Owner / repository, Transport.
export function sourceFacts(source: CloneSource): { label: string; value: string }[] {
  if (source.host === undefined || source.project === undefined || source.transport === undefined) return [];
  return [
    { label: "Host", value: source.host },
    { label: "Owner / repository", value: source.project },
    { label: "Transport", value: source.transport },
  ];
}

// `#clone-source-status`: an empty field informs, a typed one warns, a URL it can read is ready (the board's two
// symbols), and an unencrypted HTTP source is called out.
export function sourceStatus(source: CloneSource, typed: string): CloneItem {
  if (source.error !== undefined) return { symbol: typed.trim() ? "alert" : "info", message: source.error };
  if (source.transport === "HTTP") return { symbol: "alert", message: "Unencrypted connection · HTTP" };
  return { symbol: "check", message: "Repository URL recognized." };
}

// ---- the destination ------------------------------------------------------------------------------------------------

export interface DestinationParts {
  // The path as the destination environment reaches it: a distribution's clone names its UNC share.
  resolved: string;
  // The folder Git runs in. Absent when the typed path has no parent, which the clone plan cannot take.
  parent?: string;
  // The one folder name Git creates there. Absent while the field holds a parent and no name.
  folder?: string;
  sep: string;
  // The typed path is absolute in a form Git can be given.
  absolute: boolean;
}

const windowsSeparator = /\\/;
const windowsPrefix = /^(?:[A-Za-z]:[\\/]|\\\\)/;
const posixPrefix = /^\/(?!\/)|^~\//;
// The characters a Windows path cannot hold after its drive (built from a string: no control characters in source).
const invalidName = new RegExp('[<>:"|?*\\u0000-\\u001f]');

// The root a path hangs from, so that putting its names back together gives the same path.
function rootOf(path: string, sep: string): string {
  const drive = /^[A-Za-z]:[\\/]/.exec(path)?.[0];
  if (drive !== undefined) return drive;
  const unc = /^\\\\[^\\]+\\[^\\]+/.exec(path)?.[0];
  if (unc !== undefined) return `${unc}${sep}`;
  return path.startsWith("/") ? "/" : "";
}

export function destinationParts(typed: string, environment: EnvironmentDto | undefined): DestinationParts {
  const path = locatedPath(environment, typed);
  const sep = windowsSeparator.test(path) ? "\\" : "/";
  const absolute = windowsPrefix.test(path) || posixPrefix.test(path);
  const prefix = rootOf(path, sep);
  const body = path.slice(prefix.length);
  const parts = body.split(sep).filter((part) => part !== "" && part !== ".");
  // A trailing separator names a parent: the folder Git would create has not been typed yet.
  const folder = body !== "" && path.endsWith(sep) ? undefined : parts.pop();
  const rest = parts.join(sep);
  let parent: string | undefined = prefix.replace(/[\\/]$/, sep);
  if (rest) parent = `${prefix}${rest}`;
  else if (prefix === "") parent = undefined;
  return {
    resolved: path,
    ...(parent !== undefined && { parent }),
    ...(folder !== undefined && { folder }),
    sep,
    absolute,
  };
}

export interface DestinationInput {
  // What the Folder field holds now.
  typed: string;
  // The environment the select offers; the destination path itself decides it (T7), and the check's answer syncs it.
  environment?: EnvironmentDto;
  // The environments the app knows, for the note and the select; absent when they could not be listed.
  environments?: readonly EnvironmentEntryDto[];
  source: CloneSource;
  // The answer of check_location for the destination, once it arrived.
  check?: LocationCheckDto;
  // The answer for the destination's parent, which is asked only when the destination is not there.
  parentCheck?: LocationCheckDto;
  // Why the check could not answer at all (a path the IPC refuses, for instance).
  failure?: string;
  // A check is in flight: no answer for this destination is known yet.
  pending?: boolean;
  // The last clone of this source failed: the button offers the same clone again.
  retry?: boolean;
}

export interface DestinationView {
  items: CloneItem[];
  enabled: boolean;
  label: "Clone" | "Try again" | "Open";
  // The destination already holds the clone of the source URL: the button opens it instead of cloning (T14).
  alreadyCloned: boolean;
  parts: DestinationParts;
}

const slowPath = "Slow path · WSL access to mounted Windows drives can be slower.";

// The distributions the list says can clone, matched ignoring case as the backend does.
function enabledDistros(environments: readonly EnvironmentEntryDto[] | undefined): string[] | undefined {
  return environments?.filter((entry) => entry.kind === "wsl" && entry.enabled).map((entry) => entry.name.toLowerCase());
}

// A distribution that is not enabled, as the note under Destination names it ("WSL · Debian"); absent when the
// environment is the host, is enabled, or nothing listed says it is not.
export function disabledEnvironment(
  environment: EnvironmentDto | undefined,
  environments: readonly EnvironmentEntryDto[] | undefined,
): string | undefined {
  const enabled = enabledDistros(environments);
  if (environment?.kind !== "wsl" || enabled === undefined) return undefined;
  return enabled.includes(environment.distro.toLowerCase()) ? undefined : `WSL · ${environment.distro}`;
}

// `#clone-credentials`, the board's single muted line: the destination environment's own keys and credentials are
// what Git uses there. Absent while no environment is known.
export function credentialLine(environment: EnvironmentDto | undefined, resolvedPath: string): string | undefined {
  if (!environment) return undefined;
  return `Uses the SSH keys and credentials of ${environmentLabel(environment, resolvedPath)}`;
}

const notEnabled = (environment: EnvironmentDto, resolvedPath: string): CloneItem =>
  ({ symbol: "alert", message: `${environmentLabel(environment, resolvedPath)} is not enabled.`, settings: true });

function slowNote(...checks: (LocationCheckDto | undefined)[]): CloneItem[] {
  const slow = checks.some((check) => check?.warnings?.some((warning) => warning.code === "slow_windows_mount"));
  return slow ? [{ symbol: "alert", message: slowPath }] : [];
}

// What `#clone-validation` says and whether `#clone-submit` can be pressed, for the typed destination and the
// source. The board refuses a destination that is (inside) a known repository, offers a parent that is missing
// because Git creates it, and refuses a distribution that is not enabled; the rest is the check's own answer. A
// destination that already holds the clone of the source URL is the board's "Already cloned here", and its button
// reads "Open" (T14).
export function destinationView(input: DestinationInput): DestinationView {
  const parts = destinationParts(input.typed, input.environment);
  const cloneLabel = input.retry ? "Try again" : "Clone";
  const say = (
    items: CloneItem[], enabled = false, extra: CloneItem[] = [],
    label: DestinationView["label"] = cloneLabel, alreadyCloned = false,
  ): DestinationView => ({ items: [...items, ...extra], enabled, label, alreadyCloned, parts });

  // The path decides the environment, so a destination that names a distribution that is not enabled says so first.
  if (input.check?.state === "distributionNotEnabled") return say([notEnabled(input.check.environment, parts.resolved)]);
  const disabled = disabledEnvironment(input.environment, input.environments);
  if (input.environment && disabled) return say([notEnabled(input.environment, parts.resolved)]);

  const typed = input.typed.trim();
  if (!typed) return say([{ symbol: "info", message: "Choose a destination folder." }]);
  // The board reads a path by its own spelling; a folder name is what Git is given, never a path.
  const windowsForm = windowsPrefix.test(parts.resolved);
  if (!parts.absolute || (windowsForm && invalidName.test(parts.resolved.replace(/^[A-Za-z]:|^\\\\[^\\]+\\[^\\]+/, "")))) {
    return say([{
      symbol: "alert",
      message: windowsForm
        ? "Enter an absolute Windows path without invalid characters."
        : "Enter a WSL path starting with / or ~/.",
    }]);
  }
  if (parts.folder === undefined) return say([{ symbol: "info", message: "Choose a destination folder." }]);
  if (input.failure !== undefined) return say([{ symbol: "alert", message: input.failure }]);
  if (input.pending || !input.check) return say([]);

  const ready = input.source.name !== undefined;
  const check = input.check;
  const notEmpty = () => say([{ symbol: "alert", message: "Folder exists and is not empty · Nothing is overwritten." }],
    false, slowNote(check, input.parentCheck));
  switch (check.state) {
    // The backend read the destination's origin remote and it is this clone: the board offers it instead of refusing
    // the folder, and the button opens it (T14). Nothing is cloned over what is already there.
    case "alreadyCloned":
      return say([{ symbol: "check", message: "Already cloned here" }], true, slowNote(check, input.parentCheck), "Open", true);
    // The destination is (inside) a repository: the board never overwrites what is there.
    case "ready":
    case "alreadyOpen":
    case "worktree":
    case "subfolder":
      return notEmpty();
    case "missingFolder": {
      const parent = input.parentCheck;
      if (!parent) return say([]);
      if (parent.state === "distributionNotEnabled") return say([notEnabled(parent.environment, parts.resolved)]);
      const items: CloneItem[] = parent.state === "missingFolder"
        ? [{ symbol: "info", message: "Parent folder is missing · It will be created." }]
        : [{ symbol: "check", message: "Destination available." }];
      return say(items, ready, slowNote(check, parent));
    }
    case "notARepository":
      if (check.destinationNotEmpty) return notEmpty();
      return say([{ symbol: "check", message: "Destination available." }], ready, slowNote(check, input.parentCheck));
    default:
      // Every state of the IPC's answer is handled above; a state added later has nothing to say here yet.
      return say([]);
  }
}

// ---- progress ---------------------------------------------------------------------------------------------------------

// Git's phases in the order it runs them, with the board's names.
export const phaseOrder: ClonePhaseDto[] = ["counting", "compressing", "receiving", "resolvingDeltas", "updatingFiles"];

export const phaseLabels: Record<ClonePhaseDto, string> = {
  counting: "Counting objects",
  compressing: "Compressing objects",
  receiving: "Receiving objects",
  resolvingDeltas: "Resolving deltas",
  updatingFiles: "Updating files",
};

// One meter for the whole clone: each phase is a slice of it, so a value never goes back. Git reports the work of
// the phase it is in, not of the clone, and the IPC has no overall figure.
export function progressOf(phase: ClonePhaseDto, percent: number): number {
  const index = Math.max(0, phaseOrder.indexOf(phase));
  const within = Math.min(100, Math.max(0, percent));
  return Math.round(((index + within / 100) / phaseOrder.length) * 100);
}

// `#clone-phase`: the phase, how far Git is inside it and, when Git printed them, its own counts.
export function phaseCaption(phase: ClonePhaseDto, percent: number, done?: number, total?: number): string {
  const counts = done !== undefined && total !== undefined ? ` · ${done} / ${total}` : "";
  return `${phaseLabels[phase]} · ${Math.round(percent)}%${counts}`;
}

// What the polite `#clone-milestone` says: the phase's name, announced when the phase changes and not for every
// percent inside it.
export function milestoneOf(phase: ClonePhaseDto): string {
  return phaseLabels[phase];
}

// ---- outcomes -------------------------------------------------------------------------------------------------------

export type CloneResultView =
  // Git finished and the backend opened the repository: the dialog closes and the tab opens.
  | { kind: "cloned"; repository: RepositoryDto; destination: PathDto; feedback: string }
  // The destination environment does not know the host's key, or knows a different one: the confirmation shows the
  // report (T11), and the result line says what happened.
  | { kind: "hostKey"; report: HostKeyReportDto; items: CloneItem[] }
  // A failure to retry, and a stop that left its inputs as they were.
  | { kind: "failed" | "error"; items: CloneItem[]; retry: true }
  | { kind: "stopped"; items: CloneItem[] };

const accountSettings = "Check account in Settings";
const failureTexts: Partial<Record<CloneFailureCode, (host: string, transport: CloneTransport | undefined) => CloneItem[]>> = {
  clone_authentication_failed: (host) =>
    [{ symbol: "alert", message: `Authentication failed for ${host}`, link: accountSettings }],
  clone_network_unreachable: () =>
    [{ symbol: "alert", message: "Network unreachable. Check your connection, then try again." }],
  clone_repository_not_found: (host, transport) => [{
    symbol: "alert",
    message: "Repository not found or no access. Check the URL or select another repository.",
    ...(transport === "HTTPS" && host === "github.com" && { link: accountSettings }),
  }],
  clone_destination_not_empty: () =>
    [{ symbol: "alert", message: "Folder exists and is not empty · Nothing is overwritten." }],
};

// What a clone left at its destination, said in a way the IPC can back: the disk state it reported.
function diskItem(disk: DestinationAfterDto, destination: PathDto): CloneItem {
  switch (disk.state) {
    case "nothing": return { symbol: "info", message: `Nothing was left at ${destination.display}.` };
    case "emptyDirectory": return { symbol: "info", message: `An empty folder was left at ${destination.display}.` };
    case "cloned": return { symbol: "info", message: `The clone was written to ${destination.display}.` };
    case "partial":
      return {
        symbol: "alert",
        message: `${disk.entries} ${disk.entries === 1 ? "entry was" : "entries were"} left at ${destination.display} · ${disk.cleanupError}`,
      };
  }
}

function inputsOf(result: CloneInputsDto, source: CloneSource): CloneInputsDto {
  return { ...result, plan: { ...result.plan, url: source.text || result.plan.url } };
}

// What `#clone-result` says for the clone's final event. A failure keeps the board's own sentences for the kinds it
// draws and the IPC's pinned message for the others; a stop says what it left at the destination, and a clone that
// finished but could not be opened says so — it never claims nothing was cloned.
export function resultView(result: CloneFinalDto, source: CloneSource, destinationLabel?: string): CloneResultView {
  switch (result.outcome) {
    case "cloned": {
      const { repository, destination } = result;
      return {
        kind: "cloned", repository, destination,
        feedback: `Cloned ${directoryName(repository.root.display)} to ${destination.display}`,
      };
    }
    case "hostKeyRequired":
    case "hostKeyChanged": {
      const { report } = result;
      // The board names the destination environment: that is where the clone ran and whose known_hosts a key writes.
      const label = destinationLabel ?? environmentLabel(report.environment, report.knownHosts?.display ?? "");
      const host = `${report.host}:${report.port}`;
      const message = result.outcome === "hostKeyRequired"
        ? `The host key for ${host} is not known by ${label}.`
        : `The host key for ${host} has changed since ${label} last trusted it.`;
      return { kind: "hostKey", report, items: [{ symbol: "alert", message }] };
    }
    case "failed": {
      const actual = source.host === undefined ? parseCloneSource(result.plan.url) : source;
      const texts = failureTexts[result.code];
      if (texts) return { kind: "failed", items: texts(actual.host ?? result.plan.url, actual.transport), retry: true };
      // A kind the board does not draw: the IPC's curated words and its own message, never invented ones.
      const error = errorMessage({ code: result.code, message: result.output.stderr.trim() });
      const detail = result.output.stderr.trim();
      return {
        kind: "failed", retry: true,
        items: [{ symbol: "alert", message: error.title }, ...(detail ? [{ symbol: "info" as const, message: detail }] : [])],
      };
    }
    case "cancelled":
    case "cancelIncomplete": {
      const { destination, disk } = inputsOf(result, source);
      const items: CloneItem[] = [{ symbol: "info", message: "Clone stopped" }, diskItem(disk, destination)];
      if (result.outcome === "cancelIncomplete") {
        items.push({
          symbol: "alert",
          message: `Part of the clone may still be running, so ${destination.display} can still change.`,
        });
      }
      return { kind: "stopped", items };
    }
    case "error": {
      const error = errorMessage(result);
      const detail = result.message.trim();
      return {
        kind: "error", retry: true,
        items: [{ symbol: "alert", message: error.title }, ...(detail ? [{ symbol: "info" as const, message: detail }] : [])],
      };
    }
  }
}
