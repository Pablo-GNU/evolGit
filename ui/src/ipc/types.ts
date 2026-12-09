// JSON wire types from src-tauri/src/ipc/dto.rs and ipc/error.rs.
// Rust Option fields marked skip_serializing_if are absent, never null.
export interface PathDto {
  display: string;
  raw: string;
}

export type LocationDto =
  | { kind: "native" | "windowsMountedInWsl" | "otherUnc" }
  | { kind: "wslUnc"; distro: string };

export type WarningDto =
  | { code: "wsl_unc_path"; distro: string }
  | { code: "slow_windows_mount" };

// Where a repository is served: Git on the host, or the agent of a WSL distribution.
export type EnvironmentDto =
  | { kind: "native" }
  | { kind: "wsl"; distro: string };

export interface GitDto {
  version: string;
  supportsPathFormatAbsolute: boolean;
  supportsWorktreeListZ: boolean;
}

export interface RepositoryDto {
  id: string;
  root: PathDto;
  commonDir: PathDto;
  kind: "normal" | "bare";
  isLinkedWorktree: boolean;
  location: LocationDto;
  environment: EnvironmentDto;
  warnings: WarningDto[];
  git: GitDto;
}

// Environment list (src-tauri/src/ipc/environments.rs, fixtures environments.json and
// enable-environment.json). The host entry has no `agent`; `wslVersion` is absent for it.
export type AgentStatusDto =
  // "not_checked": not enabled, nothing known about its agent (stopped, so looking would start it, or
  // the read-only check failed). Not enabled with no `agentVersion` is "not installed".
  | { status: "not_enabled" | "not_checked" | "install_needed" | "starting" | "ready" }
  | { status: "failed"; code: string; message: string };

export interface EnvironmentEntryDto {
  // "Windows" or "Linux" for the host, the distribution's name for WSL.
  name: string;
  kind: "native" | "wsl";
  // "other" is any state that is neither running nor stopped (installing, converting...).
  state: "running" | "stopped" | "other";
  wslVersion?: number;
  isDefault: boolean;
  enabled: boolean;
  agent?: AgentStatusDto;
  // Another tool (Docker Desktop, Rancher Desktop) owns this distribution: enable_environment
  // refuses it with `tool_owned_distribution`. `owner` is present exactly when `toolOwned`.
  toolOwned: boolean;
  owner?: string;
  // What the distribution's ready agent reported in its hello; absent while it is not ready.
  git?: GitDto;
  // The agent version installed there when known (the ready agent's hello, or what this app last
  // installed); absent when unknown. `agentUpdateAvailable` comes with it: it differs from the bundled one.
  agentVersion?: string;
  agentUpdateAvailable?: boolean;
  // Only on the host entry: tool-owned distributions left out because they were not asked for.
  hiddenToolOwned?: number;
  // Only on the host entry of a Windows whose WSL could not be listed: the host (and any enabled distribution) is
  // still listed, and this says why the rest is missing. It is not an error of the call.
  wslProblem?: WslProblemDto;
}

// `wsl_unavailable`: there is no wsl.exe (the board's "WSL isn't installed on this PC"); `wsl_list_failed`: it exists
// but listing failed, and `message` is its real output (the board's "WSL couldn't be listed").
export interface WslProblemDto {
  code: "wsl_unavailable" | "wsl_list_failed";
  message: string;
}

// enable_environment answers with the plan when the call carried no valid confirmation
// (nothing was done), and with the environment once it is enabled.
export type EnableEnvironmentDto =
  | {
    outcome: "plan";
    distro: string;
    willStart: boolean;
    agentVersion: string;
    // `~` is the distribution's home.
    agentPath: string;
    // Single use: send it back to enable_environment to confirm.
    confirmation: string;
  }
  | { outcome: "enabled"; environment: EnvironmentEntryDto };

// install_agent answers like enable_environment, but installing never enables the distribution:
// the plan when the call carried no valid confirmation, the environment (still not enabled) once installed.
// A confirmation of enable_environment does not confirm an install, nor the other way round.
export type InstallAgentDto =
  | {
    outcome: "plan";
    distro: string;
    willStart: boolean;
    agentVersion: string;
    // `~` is the distribution's home.
    agentPath: string;
    // Single use: send it back to install_agent to confirm.
    confirmation: string;
  }
  | { outcome: "installed"; environment: EnvironmentEntryDto };

export interface ReasonDto {
  reason?: string;
}

export interface WorktreeDto {
  path: PathDto;
  head?: string;
  branch?: string;
  kind: "main" | "linked" | "bare";
  detached: boolean;
  locked?: ReasonDto;
  prunable?: ReasonDto;
  existsOnDisk: boolean;
  isSelectedRoot: boolean;
}

export type BranchHeadDto =
  | { kind: "named"; name: string }
  | { kind: "detached" | "unknown" };

export interface AheadBehindDto {
  ahead: number;
  behind: number;
}

export interface BranchDto {
  oid?: string;
  head: BranchHeadDto;
  upstream?: string;
  aheadBehind?: AheadBehindDto;
}

export const fileChangeKinds = [
  "unmodified", "modified", "typeChanged", "added", "deleted", "renamed", "copied", "updatedUnmerged",
] as const;

export interface FileChangeDto {
  path: PathDto;
  kind: (typeof fileChangeKinds)[number];
  originalPath?: PathDto;
}

export const conflictKinds = [
  "bothDeleted", "addedByUs", "deletedByThem", "addedByThem", "deletedByUs", "bothAdded", "bothModified",
] as const;

export interface ConflictDto {
  path: PathDto;
  kind: (typeof conflictKinds)[number];
}

export interface GroupsDto {
  staged: FileChangeDto[];
  unstaged: FileChangeDto[];
  untracked: PathDto[];
  conflicted: ConflictDto[];
}

export interface WorktreeStatusDto {
  branch: BranchDto;
  groups: GroupsDto;
  worktree: WorktreeDto;
}

export const ipcErrorCodes = [
  "invalid_path",
  "git_missing",
  "git_too_old",
  "not_a_repository",
  "dubious_ownership",
  "path_outside_repository",
  "bare_repository_has_no_work_tree",
  "worktree_missing",
  "git_failed",
  "timeout",
  "output_too_large",
  "parse_error",
  "unknown_repository",
  "internal_error",
  // WSL agent transport (src-tauri/tests/fixtures/ipc/errors.json).
  "wsl_unavailable",
  "distro_not_found",
  "agent_not_installed",
  "agent_failed",
  "protocol_mismatch",
  // A bare Linux path on a Windows host (D9).
  "linux_path_on_windows",
  // A tool-owned distribution (Docker Desktop...) is never enabled.
  "tool_owned_distribution",
  // wsl.exe exists but listing the distributions failed (wsl_unavailable means it does not exist).
  "wsl_list_failed",
  // The result of one request does not fit in a response line; only that request fails.
  "response_too_large",
] as const;

export type IpcErrorCode = (typeof ipcErrorCodes)[number];

export interface IpcError {
  code: IpcErrorCode;
  message: string;
}
