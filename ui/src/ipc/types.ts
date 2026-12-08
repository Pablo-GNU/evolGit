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
  warnings: WarningDto[];
  git: GitDto;
}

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
] as const;

export type IpcErrorCode = (typeof ipcErrorCodes)[number];

export interface IpcError {
  code: IpcErrorCode;
  message: string;
}
