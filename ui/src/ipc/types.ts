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

// Whether open_repository registered the repository, or Open only goes to a tab that already has it.
// One repository is one handle (D2): its identity is the environment plus the common Git directory.
export type OpenOutcomeDto = "opened" | "alreadyOpen";

// The answer of open_repository (src-tauri/tests/fixtures/ipc/open-repository.json): the repository with
// `outcome` beside its fields. "alreadyOpen" means the call registered nothing and `id` is the tab to show,
// answered as it was opened, whichever folder named the repository.
export type OpenRepositoryDto = RepositoryDto & { outcome: OpenOutcomeDto };

// The read-only check Open runs before it opens anything (src-tauri/tests/fixtures/ipc/location-check.json):
// one state for an environment and a path, and nothing registered, so typing a path never changes what is open.
// `root` is the resolved repository root and is present exactly for "ready", "alreadyOpen", "worktree", "subfolder"
// and "alreadyCloned"; `repositoryId` names the open tab and is present exactly for "alreadyOpen".
export type LocationCheckStateDto =
  // Open would register this repository.
  | "ready"
  // The app already has it open: Open goes to that tab.
  | "alreadyOpen"
  // A linked worktree's own folder: Open registers the repository with it selected.
  | "worktree"
  // A folder inside a worktree: Open resolves it to `root`.
  | "subfolder"
  // The folder exists and is not a Git repository or worktree.
  | "notARepository"
  // The folder is not there.
  | "missingFolder"
  // The path belongs to a distribution that is not enabled for EvolGit; `environment` names it.
  | "distributionNotEnabled"
  // The Clone dialog's destination already holds the clone of the URL it asked about (T14): the app opens that clone
  // instead of cloning over it. Only a check that carried a URL answers it; Open's own check never does.
  | "alreadyCloned";

export interface LocationCheckDto {
  state: LocationCheckStateDto;
  environment: EnvironmentDto;
  root?: PathDto;
  repositoryId?: string;
  // The owning repository of a linked worktree; root still names the selected checkout.
  worktreeRepositoryRoot?: PathDto;
  // A native Clone preview found a blocked destination that is not a repository.
  destinationNotEmpty?: boolean;
  // Notes that do not change the state, such as the slow /mnt/c path; absent when there are none.
  warnings?: WarningDto[];
}

// The Recent list (src-tauri/tests/fixtures/ipc/recent-repositories.json): at most ten entries, most recent first.
// Nothing else is kept: no credentials, no repository content. A missing, unreadable or corrupt file is an empty list.
export interface RecentRepositoryDto {
  // The last component of the repository root, for the list.
  name: string;
  // With the path, what makes two entries the same repository.
  environment: EnvironmentDto;
  path: PathDto;
  // Milliseconds since the Unix epoch, from the app's clock.
  lastOpenedAt: number;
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

// Working tree (src-tauri/tests/fixtures/ipc/worktree-actions.json).
export type DiffSideDto = "staged" | "unstaged" | "untracked";
export interface WorktreeDiffRequest {
  repositoryId: string;
  worktreePathRaw: string;
  side: DiffSideDto;
  pathRaw: string;
  snapshotToken?: string;
}

export interface PatchHunkDto {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  text: string;
}

export type DiffContentDto =
  | { kind: "patch"; header: string; hunks: PatchHunkDto[] }
  | { kind: "untracked"; text: string }
  | { kind: "unavailable"; reason: "binary" | "nonUtf8" | "tooLarge" | "noPatch" | "unsupported" | "unreadable" };

export interface WorktreeDiffDto {
  side: DiffSideDto;
  path: PathDto;
  originalPath?: PathDto;
  content: DiffContentDto;
  // Only patches that can be used to review a hunk have a key.
  hunkReview?: string;
}

export type StageDirectionDto = "stage" | "unstage";
export type StageScopeDto =
  | { kind: "all" }
  | { kind: "file"; pathRaw: string }
  | { kind: "hunk"; pathRaw: string; index: number; review: string };

export interface WorktreeStageRequest {
  repositoryId: string;
  worktreePathRaw: string;
  direction: StageDirectionDto;
  scope: StageScopeDto;
  // The token issued by commitContext for the selected worktree.
  snapshotToken: string;
}

export type StageLockDto = { attempt: number; max: number; path: string };
export type StageEventDto =
  | StageLockDto
  | { event: "changed"; path: PathDto }
  // Git lost the race at write time; there is no further attempt.
  | { event: "writeLocked"; path: string };

export type DiscardScopeDto =
  | { kind: "all" }
  | { kind: "file"; pathRaw: string }
  | { kind: "hunk"; pathRaw: string; side: DiffSideDto; index: number; review: string };

export interface WorktreeDiscardPreviewRequest {
  repositoryId: string;
  worktreePathRaw: string;
  selection: { scope: DiscardScopeDto; deleteNewFiles?: boolean };
}

export interface WorktreeDiscardRequest extends WorktreeDiscardPreviewRequest {
  // The opaque review from the preview of exactly this selection.
  review: string;
}

export type DiscardActionDto =
  | "restoreHead" | "deleteStagedNew" | "deleteUntracked"
  | "reverseUnstagedHunk" | "reverseStagedHunk";

export interface DiscardPreviewDto {
  worktree: PathDto;
  steps: { action: DiscardActionDto; args: string[]; paths: PathDto[]; patch?: string }[];
  excludedNewFiles: PathDto[];
  recoveryUnavailableReason: string;
  review: string;
}

export interface DiscardResultDto {
  // Null means the effect could not be observed, not that it was unchanged.
  effects: { path: PathDto; indexChanged: boolean | null; worktreeChanged: boolean | null }[];
  unattemptedPaths: PathDto[];
  failure?: IpcError & { action: DiscardActionDto };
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
  // The commit editor (src-tauri/tests/fixtures/ipc/errors.json).
  // Git has no user.name / user.email in the repository's environment; the message says how to set them.
  "identity_unset",
  // The plan broke a rule of Git or a limit of the boundary; nothing ran.
  "invalid_commit_plan",
  // HEAD or the staged set differ from what was reviewed, or the token was never issued for this worktree:
  // refresh the context and review again. Nothing was written.
  "stale_snapshot",
  // Another Git process holds .git/index.lock; EvolGit never removes it.
  "index_locked",
  // Another commit of this repository is still running.
  "commit_busy",
  // Repositories served by a WSL distribution's agent cannot commit yet.
  "wsl_commit_unavailable",
  // cancel_commit named a commit that is not running (finished, or never started).
  "unknown_operation",
  "stage_unreadable",
  // An index write overlaps another write, or wrote successfully but could not read fresh status.
  "write_busy",
  "index_refresh_failed",
  // Discard preview is read-only; exact recovery must be proven before execution.
  "discard_unavailable",
  "discard_missing_capability",
  // The clone and its host key (src-tauri/tests/fixtures/ipc/errors.json). The destination path decides the
  // environment: one clone per destination at a time, and a distribution destination runs that
  // distribution's own agent (T8) while a distribution that is not enabled is refused here.
  "invalid_clone_plan",
  "clone_busy",
  "clone_in_distribution_unavailable",
  // The stable code of each way a clone can fail; a failed outcome carries one of them.
  "clone_authentication_failed",
  "clone_network_unreachable",
  "clone_repository_not_found",
  "clone_destination_not_empty",
  "clone_failed",
  // The code of a clone that Stop ended: nothing is left at the destination.
  "clone_cancelled",
  // Host keys: the key Git saw is not trusted, the known key changed, the check could not run,
  // the accepted fingerprint is not presented now, or known_hosts could not be written.
  "clone_host_key_unknown",
  "clone_host_key_changed",
  "clone_host_key_check_failed",
  "clone_host_key_external_trust_required",
  "clone_host_key_git_config_unreadable",
  "clone_host_key_review_stale",
  "clone_host_key_fingerprint_mismatch",
  "clone_host_key_write_failed",
] as const;

export type IpcErrorCode = (typeof ipcErrorCodes)[number];

export interface IpcError {
  code: IpcErrorCode;
  message: string;
}

// Commit editor (src-tauri/tests/fixtures/ipc/commit-*.json). Optional fields are absent, never null.
export type CommitModeDto = "new" | "amend" | "reword";
// "followConfig" passes no signing flag; "sign" is -S; "noSign" is --no-gpg-sign.
export type SigningDto = "followConfig" | "sign" | "noSign";

// What commit_preview and commit take. Checked again in Rust: a rule broken answers invalid_commit_plan.
export interface CommitPlanDto {
  message: string;
  mode: CommitModeDto;
  // Only with "amend" or "reword".
  resetAuthor: boolean;
  skipHooks: boolean;
  signOff: boolean;
  signing: SigningDto;
  allowEmpty: boolean;
  // Each "Name <email>".
  coAuthors: string[];
}

export interface StagedCountsDto {
  total: number;
  added: number;
  modified: number;
  deleted: number;
  renamed: number;
  copied: number;
  typeChanged: number;
}

export interface StagedSummaryDto {
  files: FileChangeDto[];
  counts: StagedCountsDto;
}

export interface TipCommitDto {
  sha: string;
  subject: string;
  body: string;
  // The tip is on the branch's upstream: amending it needs a force push EvolGit never does.
  published: boolean;
}

export type IdentityDto =
  | { status: "ok"; name: string; email: string }
  // `message` explains how to configure Git; a commit attempt is refused with the same code.
  | { status: "unset"; code: "identity_unset"; message: string; missingName: boolean; missingEmail: boolean };

export type GpgFormatDto =
  | { kind: "openpgp" | "x509" | "ssh" }
  | { kind: "other"; value: string };

export interface SigningConfigDto {
  gpgsign: boolean;
  format: GpgFormatDto;
  hasSigningKey: boolean;
}

export interface CommitContextDto {
  branch: BranchDto;
  staged: StagedSummaryDto;
  // Absent on an unborn branch.
  tip?: TipCommitDto;
  identity: IdentityDto;
  signing: SigningConfigDto;
  // Opaque; send it back to commit. A newer commit_context of the same worktree replaces it.
  snapshotToken: string;
}

// For display only; nothing runs it.
export interface CommitPreviewDto {
  command: string;
  // What goes to Git's stdin: the message with its Co-authored-by lines.
  message: string;
}

export interface CommitStartedDto {
  operationId: string;
}

// HEAD after the run; "unreadable" means Git could not be asked, which is not an unborn branch.
export type HeadDto =
  | { state: "commit"; oid: string }
  | { state: "unborn" | "unreadable" };

export interface OutputTailDto {
  stdout: string;
  stderr: string;
  // Older bytes were dropped.
  truncated: boolean;
}

export interface HeadSnapshotDto {
  head: BranchHeadDto;
  oid?: string;
}

export interface SnapshotDriftDto {
  head?: { before: HeadSnapshotDto; after: HeadSnapshotDto };
  stagedAdded: PathDto[];
  stagedRemoved: PathDto[];
  stagedChanged: PathDto[];
}

export type CommitFinalDto =
  // cancelIncomplete: Cancel was requested but part of the process tree may still run.
  // treeCheckFailed: a reword was committed but the tree could not be read afterwards, so whether a hook
  // changed it is unknown.
  | { outcome: "committed"; head: HeadDto; cancelIncomplete: boolean; treeCheckFailed: boolean }
  // Git or a hook refused. `code` is its exit code; absent when a signal ended Git.
  | { outcome: "failed"; code?: number; output: OutputTailDto }
  // Cancel stopped the process tree; `headMoved` is absent when HEAD could not be read. `indexChanged`: the
  // staged set differs from the review (a hook staged files); absent when it could not be read.
  | { outcome: "cancelled" | "cancelIncomplete"; head: HeadDto; headMoved?: boolean; indexChanged?: boolean }
  // A reword committed but a hook changed the tree. Nothing is undone.
  | { outcome: "rewordChangedTree"; newHead: string }
  // Refused before anything was written (or Git failed to start); `code` is a stable IpcErrorCode.
  | { outcome: "error"; code: IpcErrorCode; message: string; lockPath?: string; drift?: SnapshotDriftDto };

// Sent in order while a commit runs; "finished" is always the last. Hook stdout comes as stderr:
// Git redirects it there.
export type CommitEventDto =
  | { event: "output"; seq: number; stream: "stdout" | "stderr"; text: string }
  // Streaming stopped after limitBytes; a failed commit still carries the tail of the output.
  | { event: "outputCapped"; limitBytes: number }
  // index.lock exists: attempt `attempt` of `max` to find it gone (a visible retry counter). The last one is
  // followed by the index_locked refusal; EvolGit never removes the file.
  | { event: "waitingForLock"; attempt: number; max: number; path: string }
  | { event: "finished"; result: CommitFinalDto };

// Clone and its host key (src-tauri/tests/fixtures/ipc/clone-*.json, host-key-report.json,
// accept-host-key.json). Optional fields are absent, never null.

// The phases Git prints, in the order it runs them.
export type ClonePhaseDto = "counting" | "compressing" | "receiving" | "resolvingDeltas" | "updatingFiles";

export interface ClonePlanDto {
  // The folder Git runs in and creates the clone inside.
  parent: string;
  // One plain folder name: never a path.
  folder: string;
  // The URL Git receives, exactly as typed; its form decides whether a host key is checked.
  url: string;
}

export interface CloneStartedDto {
  operationId: string;
}

// What is at the destination once the clone ended.
export type DestinationAfterDto =
  | { state: "nothing" | "emptyDirectory" | "cloned" }
  // The folder is left at the destination because removing what the clone created failed.
  | { state: "partial"; entries: number; cleanupError: string };

// The stable codes of a failure, as the IPC layer spells the kinds Git's output was classified into.
export const cloneFailureCodes = [
  "clone_authentication_failed",
  "clone_network_unreachable",
  "clone_repository_not_found",
  "clone_destination_not_empty",
  "clone_host_key_unknown",
  "clone_host_key_external_trust_required",
  "clone_failed",
] as const;

export type CloneFailureCode = (typeof cloneFailureCodes)[number];

// The inputs a clone ran with and what it left at the destination: a failure or a stop never loses
// the URL or the folder the user chose.
export interface CloneInputsDto {
  plan: ClonePlanDto;
  destination: PathDto;
  disk: DestinationAfterDto;
}

export type CloneFinalDto =
  // Git finished and the app opened the repository it wrote; it is in the Recent list now.
  | { outcome: "cloned"; repository: RepositoryDto; destination: PathDto }
  // Nothing ran: the destination environment does not know the host key of the SSH source, or knows a
  // different one, which is never acceptable.
  | { outcome: "hostKeyRequired" | "hostKeyChanged"; report: HostKeyReportDto }
  // Git ran and refused or failed; the destination was left as it was. `exitCode` is absent when a
  // signal ended Git.
  | ({ outcome: "failed"; code: CloneFailureCode; exitCode?: number; output: OutputTailDto } & CloneInputsDto)
  // Stop ended the process tree; cancelIncomplete means part of it may still run, so what is on disk
  // can still change.
  | ({ outcome: "cancelled" | "cancelIncomplete" } & CloneInputsDto)
  // Refused before anything ran, or finished without a usable repository; `code` is a stable IPC code.
  | { outcome: "error"; code: IpcErrorCode; message: string };

// Sent in order while a clone runs; "finished" is always the last, and it is sent once.
export type CloneEventDto =
  | { event: "output"; seq: number; stream: "stdout" | "stderr"; text: string }
  // Streaming stopped after limitBytes; a failed clone still carries the tail of the output.
  | { event: "outputCapped"; limitBytes: number }
  // A phase of Git's own progress advanced; the counts are absent when Git printed none.
  | { event: "phase"; phase: ClonePhaseDto; percent: number; done?: number; total?: number }
  | { event: "finished"; result: CloneFinalDto };

// One key the server presented, as the screen shows it. The key material never reaches the UI: an
// acceptance carries the fingerprint the user saw.
export interface SshKeyDto {
  // As OpenSSH names it, for example "ssh-ed25519".
  keyType: string;
  // "SHA256:…" as `ssh-keygen -lf -` prints it.
  fingerprintSha256: string;
}

export type HostKeyStateDto = "known" | "unknown" | "changed";

// What the host-key confirmation shows, and the file an acceptance would write.
export interface HostKeyReportDto {
  // The host `ssh` uses for known_hosts, after its own configuration.
  host: string;
  port: number;
  // The user in the clone URL, when it has one.
  user?: string;
  state: HostKeyStateDto;
  keys: SshKeyDto[];
  // The environment whose known_hosts an acceptance writes.
  environment: EnvironmentDto;
  // That known_hosts, absent when the environment names none.
  knownHosts?: PathDto;
}

// What accepting one host key did: written, already trusted, or why nothing was written.
export type AcceptHostKeyDto =
  | { outcome: "written"; path: PathDto }
  | { outcome: "alreadyKnown" }
  // `code` is a stable IPC error code; nothing was written.
  | { outcome: "refused"; code: IpcErrorCode; message: string };
