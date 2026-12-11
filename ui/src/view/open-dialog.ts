import type { EnvironmentDto, EnvironmentEntryDto, LocationCheckDto, PathDto, RecentRepositoryDto, RepositoryDto } from "../ipc/types";
import { environmentLabel } from "./environments";
import { directoryName } from "./worktrees";

// The Open dialog of design/evolgit-desktop/01-workbench.html (#open-repository-dialog): its Recent list, its
// environment options and the words of #open-validation, as the board words them. Everything here is data the IPC
// answers (recent_repositories, list_environments, check_location); a state the IPC cannot answer is left out
// rather than invented, and a check never registers anything (D4).

export type StatusSymbol = "check" | "info" | "alert";

// One item of the board's #open-validation; `settings` is the themed "Enable in Settings" link of a distribution
// that is not enabled, which opens the app's Settings overlay at SSH & Environments.
export interface StatusItem { symbol: StatusSymbol; message: string; settings?: true }

export type ValidationLabel = "Open" | "Go to tab";

export interface Validation { items: StatusItem[]; enabled: boolean; label: ValidationLabel }

export interface ValidationInput {
  // What the Path field holds now.
  typed: string;
  // The answer of check_location for `typed`, once it has arrived.
  check?: LocationCheckDto;
  // Why the check could not answer at all (a path the IPC refuses, for instance), in the Open flow's own words
  // (openErrorMessage); `settings` is the refusal that only enabling a distribution fixes.
  failure?: { message: string; settings?: true };
  // A check is in flight: no answer for this path is known yet.
  pending?: boolean;
}

// The board's four Recent states; "Not found" belongs to row 9 and the IPC has nothing behind it yet, so it is
// not one of them.
export type RecentState = "Open tab" | "Closed" | "Distribution not enabled";

export interface RecentRow {
  name: string;
  // "Windows", "Linux" or "WSL · <distro>", as the repository's environment reads.
  environment: string;
  path: string;
  // When it was last opened, in the board's words ("Today, 09:08").
  opened: string;
  state: RecentState;
  disabled: boolean;
  // The row is a distribution that is not enabled: it carries "Enable in Settings" beside the button.
  enableLink: boolean;
}

export interface RecentSource {
  // The Recent list, most recent first, as recent_repositories answers it.
  recent: readonly RecentRepositoryDto[];
  // The environments the app knows, absent when they could not be listed: then no row is disabled for its
  // distribution, because nothing says it is not enabled.
  environments?: readonly EnvironmentEntryDto[];
  // Every repository the app has open, one per tab: a row whose repository one of them holds is an open tab,
  // whichever tab shows it, so a repository open in a background tab never reads "Closed" (D2).
  open?: readonly RepositoryDto[];
  now: number;
}

export interface EnvironmentOption {
  value: string;
  label: string;
  disabled: boolean;
  environment: EnvironmentDto;
}

const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const day = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();

// The board's Recent rows say "Today, 09:08", "Yesterday, 16:20" or "Jun 6, 14:31".
export function openedText(lastOpenedAt: number, now: number): string {
  const then = new Date(lastOpenedAt);
  const time = `${String(then.getHours()).padStart(2, "0")}:${String(then.getMinutes()).padStart(2, "0")}`;
  const days = Math.round((day(new Date(now)) - day(then)) / 86_400_000);
  if (days === 0) return `Today, ${time}`;
  if (days === 1) return `Yesterday, ${time}`;
  return `${months[then.getMonth()]} ${then.getDate()}, ${time}`;
}

const sameEnvironment = (one: EnvironmentDto, other: EnvironmentDto): boolean => one.kind === "wsl"
  ? other.kind === "wsl" && one.distro.toLowerCase() === other.distro.toLowerCase()
  : other.kind === "native";

// A Windows path is the same path in any case; a POSIX one is not.
const windowsPath = (path: string) => /^[A-Za-z]:|^\\\\/.test(path);
const samePath = (one: string, other: string) =>
  one === other || (windowsPath(one) && windowsPath(other) && one.toLowerCase() === other.toLowerCase());

// A repository's identity is its environment plus its location, the pair the backend compares (D2). The tab
// sessions carry that pair as the backend sent it, so the location's raw bytes decide first and the rendering is
// compared — case-insensitively for a Windows path — only when the bytes differ.
const sameRepository = (repository: RepositoryDto, environment: EnvironmentDto, path: PathDto): boolean =>
  sameEnvironment(environment, repository.environment)
  && (repository.root.raw === path.raw || samePath(path.display, repository.root.display));

// The distributions the list says are enabled, matched ignoring case as the backend does.
const enabledDistros = (environments: readonly EnvironmentEntryDto[] | undefined): string[] | undefined =>
  environments?.filter((entry) => entry.kind === "wsl" && entry.enabled).map((entry) => entry.name.toLowerCase());

export function recentRows(source: RecentSource): RecentRow[] {
  const enabled = enabledDistros(source.environments);
  const open = source.open ?? [];
  return source.recent.map((entry) => {
    const { environment, name, path, lastOpenedAt } = entry;
    const unavailable = environment.kind === "wsl" && enabled !== undefined && !enabled.includes(environment.distro.toLowerCase());
    const opened = open.some((repository) => sameRepository(repository, environment, path));
    return {
      name,
      environment: environmentLabel(environment, path.display),
      path: path.display,
      opened: openedText(lastOpenedAt, source.now),
      state: unavailable ? "Distribution not enabled" : opened ? "Open tab" : "Closed",
      disabled: unavailable,
      enableLink: unavailable,
    };
  });
}

// The board's #open-environment: the host and each WSL distribution; a distribution that is not enabled is listed
// and cannot be chosen, marked "· Not enabled".
export function environmentOptions(environments: readonly EnvironmentEntryDto[] | undefined): EnvironmentOption[] {
  if (!environments) return [];
  const options: EnvironmentOption[] = [];
  const host = environments.find((entry) => entry.kind === "native");
  if (host) options.push({ value: "native", label: host.name, disabled: false, environment: { kind: "native" } });
  for (const entry of environments) {
    if (entry.kind !== "wsl") continue;
    options.push({
      value: entry.name,
      label: `WSL · ${entry.name}${entry.enabled ? "" : " · Not enabled"}`,
      disabled: !entry.enabled,
      environment: { kind: "wsl", distro: entry.name },
    });
  }
  return options;
}

// The value of the option that names `environment`, for keeping #open-environment in step with the check.
export function optionValue(environment: EnvironmentDto): string {
  return environment.kind === "wsl" ? environment.distro : "native";
}

// The path as the environment reaches it. A distribution serves its own filesystem, and the app names that
// filesystem by its UNC share, which is the only form check_location and open_repository route to its agent; a
// path that already names its environment is used as it is.
export function locatedPath(environment: EnvironmentDto | undefined, typed: string): string {
  const path = typed.trim();
  if (!environment || environment.kind !== "wsl" || !/^\/(?!\/)/.test(path)) return path;
  return `\\\\wsl.localhost\\${environment.distro}${path.replaceAll("/", "\\")}`;
}

const slowPath = "Slow path · WSL access to mounted Windows drives can be slower.";

function found(check: LocationCheckDto): { items: StatusItem[]; enabled: boolean; label: ValidationLabel } {
  switch (check.state) {
    case "distributionNotEnabled":
      return {
        items: [{ symbol: "alert", message: `${environmentLabel(check.environment, "")} is not enabled.`, settings: true }],
        enabled: false, label: "Open",
      };
    case "ready":
      return { items: [{ symbol: "check", message: "Ready to open" }], enabled: true, label: "Open" };
    case "alreadyOpen":
      return { items: [{ symbol: "check", message: "Already open" }], enabled: true, label: "Go to tab" };
    case "worktree": {
      const repository = check.worktreeRepositoryRoot ?? check.root;
      return {
        items: [{
          symbol: "info",
          message: `Worktree of ${directoryName(repository?.display ?? "")} · opens the repository with this worktree selected`,
        }],
        enabled: true, label: "Open",
      };
    }
    case "subfolder": {
      const items: StatusItem[] = [{ symbol: "check", message: "Ready to open" }];
      if (check.root) items.push({ symbol: "info", message: `Repository root: ${check.root.display}` });
      return { items, enabled: true, label: "Open" };
    }
    // A Clone destination that already holds that clone (T14). Open's check carries no URL, so this state never reaches
    // this dialog; the case keeps the switch total and would say the board's words if it ever did.
    case "alreadyCloned":
      return { items: [{ symbol: "check", message: "Already cloned here" }], enabled: true, label: "Open" };
    case "notARepository":
      return { items: [{ symbol: "alert", message: "Not a Git repository." }], enabled: false, label: "Open" };
    case "missingFolder":
      return { items: [{ symbol: "alert", message: "Folder not found." }], enabled: false, label: "Open" };
  }
}

// What #open-validation says and whether #open-submit can be pressed, from the check's answer for the typed path.
export function validationView(input: ValidationInput): Validation {
  const typed = input.typed.trim();
  if (!typed) {
    return { items: [{ symbol: "info", message: "Choose a recent repository or enter a path." }], enabled: false, label: "Open" };
  }
  if (input.failure !== undefined) {
    return { items: [{ symbol: "alert", ...input.failure }], enabled: false, label: "Open" };
  }
  if (input.pending || !input.check) return { items: [], enabled: false, label: "Open" };
  const { items, enabled, label } = found(input.check);
  if (input.check.warnings?.some((warning) => warning.code === "slow_windows_mount")) {
    items.push({ symbol: "alert", message: slowPath });
  }
  return { items, enabled, label };
}
