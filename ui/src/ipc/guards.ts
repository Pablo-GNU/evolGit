import {
  cloneFailureCodes,
  conflictKinds,
  fileChangeKinds,
  ipcErrorCodes,
  type AcceptHostKeyDto,
  type AgentStatusDto,
  type AheadBehindDto,
  type BranchDto,
  type BranchHeadDto,
  type CloneEventDto,
  type CloneFinalDto,
  type CloneInputsDto,
  type ClonePlanDto,
  type CloneStartedDto,
  type CommitContextDto,
  type CommitEventDto,
  type CommitFinalDto,
  type CommitPreviewDto,
  type CommitStartedDto,
  type DestinationAfterDto,
  type DiffContentDto,
  type DiscardPreviewDto,
  type DiscardResultDto,
  type GpgFormatDto,
  type HeadDto,
  type HeadSnapshotDto,
  type HostKeyReportDto,
  type IdentityDto,
  type OutputTailDto,
  type SigningConfigDto,
  type SnapshotDriftDto,
  type SshKeyDto,
  type StagedCountsDto,
  type StagedSummaryDto,
  type TipCommitDto,
  type ConflictDto,
  type EnableEnvironmentDto,
  type EnvironmentDto,
  type EnvironmentEntryDto,
  type FileChangeDto,
  type GitDto,
  type GroupsDto,
  type InstallAgentDto,
  type IpcError,
  type LocationCheckDto,
  type LocationDto,
  type OpenRepositoryDto,
  type PatchHunkDto,
  type PathDto,
  type ReasonDto,
  type RecentRepositoryDto,
  type RepositoryDto,
  type WarningDto,
  type StageEventDto,
  type StageLockDto,
  type WorktreeDiffDto,
  type WorktreeDto,
  type WorktreeStatusDto,
  type WslProblemDto,
} from "./types";

type Guard<T> = (value: unknown) => value is T;
type Shape<T> = {
  [K in keyof T]-?: {} extends Pick<T, K>
    ? { optional: Guard<Required<T>[K]> }
    : Guard<T[K]>;
};

function object<T extends object>(shape: Shape<T>): Guard<T> {
  const keys = Object.keys(shape) as (keyof T & string)[];
  return (value): value is T => {
    if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
    const prototype: unknown = Object.getPrototypeOf(value);
    if (prototype !== Object.prototype && prototype !== null) return false;
    if (Reflect.ownKeys(value).some((key) => !Object.hasOwn(shape, key))) return false;
    const data = value as Record<string, unknown>;
    return keys.every((key) => {
      const field = shape[key];
      const present = Object.hasOwn(data, key);
      return typeof field === "function"
        ? present && field(data[key])
        : !present || field.optional(data[key]);
    });
  };
}

function arrayOf<T>(item: Guard<T>): Guard<T[]> {
  return (value): value is T[] => {
    if (!Array.isArray(value)) return false;
    for (const element of value) if (!item(element)) return false;
    return true;
  };
}

function oneOf<const T extends string>(...allowed: T[]): Guard<T> {
  return (value): value is T => allowed.some((item) => item === value);
}

function parse<T>(value: unknown, guard: Guard<T>, dto: string): T {
  if (!guard(value)) throw new TypeError(`Invalid IPC payload: ${dto}`);
  return value;
}

const string: Guard<string> = (value): value is string => typeof value === "string";
const boolean: Guard<boolean> = (value): value is boolean => typeof value === "boolean";
const u32: Guard<number> = (value): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 0xffff_ffff;

const isPath = object<PathDto>({ display: string, raw: string });

const isWslUnc = object<Extract<LocationDto, { kind: "wslUnc" }>>({
  kind: oneOf("wslUnc"), distro: string,
});
const isOtherLocation = object<Exclude<LocationDto, { kind: "wslUnc" }>>({
  kind: oneOf("native", "windowsMountedInWsl", "otherUnc"),
});
const isLocation: Guard<LocationDto> = (value): value is LocationDto =>
  isWslUnc(value) || isOtherLocation(value);

const isWslWarning = object<Extract<WarningDto, { code: "wsl_unc_path" }>>({
  code: oneOf("wsl_unc_path"), distro: string,
});
const isMountWarning = object<Extract<WarningDto, { code: "slow_windows_mount" }>>({
  code: oneOf("slow_windows_mount"),
});
const isWarning: Guard<WarningDto> = (value): value is WarningDto =>
  isWslWarning(value) || isMountWarning(value);

const isWslEnvironment = object<Extract<EnvironmentDto, { kind: "wsl" }>>({
  kind: oneOf("wsl"), distro: string,
});
const isNativeEnvironment = object<Extract<EnvironmentDto, { kind: "native" }>>({
  kind: oneOf("native"),
});
const isEnvironment: Guard<EnvironmentDto> = (value): value is EnvironmentDto =>
  isWslEnvironment(value) || isNativeEnvironment(value);

const isGit = object<GitDto>({
  version: string,
  supportsPathFormatAbsolute: boolean,
  supportsWorktreeListZ: boolean,
});

const repositoryShape = {
  id: string,
  root: isPath,
  commonDir: isPath,
  kind: oneOf("normal", "bare"),
  isLinkedWorktree: boolean,
  location: isLocation,
  environment: isEnvironment,
  warnings: arrayOf(isWarning),
  git: isGit,
} satisfies Shape<RepositoryDto>;

const isRepository = object<RepositoryDto>(repositoryShape);
// The answer of open_repository: the repository's own fields with `outcome` beside them.
const isOpenRepository = object<OpenRepositoryDto>({
  ...repositoryShape,
  outcome: oneOf("opened", "alreadyOpen"),
});

const isLocationCheckShape = object<LocationCheckDto>({
  state: oneOf(
    "ready", "alreadyOpen", "worktree", "subfolder", "notARepository", "missingFolder", "distributionNotEnabled",
    "alreadyCloned",
  ),
  environment: isEnvironment,
  root: { optional: isPath },
  repositoryId: { optional: string },
  worktreeRepositoryRoot: { optional: isPath },
  destinationNotEmpty: { optional: boolean },
  warnings: { optional: arrayOf(isWarning) },
});
// The state decides what comes with it: a payload cannot claim a root, a tab or a distribution it does not have.
const findsRepository = (state: LocationCheckDto["state"]): boolean =>
  state === "ready" || state === "alreadyOpen" || state === "worktree" || state === "subfolder"
  || state === "alreadyCloned";
const isLocationCheck: Guard<LocationCheckDto> = (value): value is LocationCheckDto =>
  isLocationCheckShape(value) &&
  (value.root !== undefined) === findsRepository(value.state) &&
  (value.repositoryId !== undefined) === (value.state === "alreadyOpen") &&
  (value.worktreeRepositoryRoot === undefined || value.state === "worktree") &&
  (value.destinationNotEmpty === undefined || (value.state === "notARepository" && value.environment.kind === "native")) &&
  (value.state !== "distributionNotEnabled" || value.environment.kind === "wsl");

const isFailedAgent = object<Extract<AgentStatusDto, { status: "failed" }>>({
  status: oneOf("failed"), code: string, message: string,
});
const isOtherAgent = object<Exclude<AgentStatusDto, { status: "failed" }>>({
  status: oneOf("not_enabled", "not_checked", "install_needed", "starting", "ready"),
});
const isAgentStatus: Guard<AgentStatusDto> = (value): value is AgentStatusDto =>
  isFailedAgent(value) || isOtherAgent(value);

const u8: Guard<number> = (value): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 0xff;

const isWslProblem = object<WslProblemDto>({ code: oneOf("wsl_unavailable", "wsl_list_failed"), message: string });

const isEnvironmentShape = object<EnvironmentEntryDto>({
  name: string,
  kind: oneOf("native", "wsl"),
  state: oneOf("running", "stopped", "other"),
  wslVersion: { optional: u8 },
  isDefault: boolean,
  enabled: boolean,
  agent: { optional: isAgentStatus },
  toolOwned: boolean,
  owner: { optional: string },
  git: { optional: isGit },
  agentVersion: { optional: string },
  agentUpdateAvailable: { optional: boolean },
  hiddenToolOwned: { optional: u32 },
  wslProblem: { optional: isWslProblem },
});

// `wslProblem` exists only on the host entry of a Windows (never on a distribution or on Linux).
const isEnvironmentEntry: Guard<EnvironmentEntryDto> = (value): value is EnvironmentEntryDto =>
  isEnvironmentShape(value) &&
  (value.wslProblem === undefined || (value.kind === "native" && value.name === "Windows"));

const isPlan = object<Extract<EnableEnvironmentDto, { outcome: "plan" }>>({
  outcome: oneOf("plan"),
  distro: string,
  willStart: boolean,
  agentVersion: string,
  agentPath: string,
  confirmation: string,
});
const isEnabled = object<Extract<EnableEnvironmentDto, { outcome: "enabled" }>>({
  outcome: oneOf("enabled"), environment: isEnvironmentEntry,
});
const isEnableEnvironment: Guard<EnableEnvironmentDto> = (value): value is EnableEnvironmentDto =>
  isPlan(value) || isEnabled(value);

const isInstallPlan = object<Extract<InstallAgentDto, { outcome: "plan" }>>({
  outcome: oneOf("plan"),
  distro: string,
  willStart: boolean,
  agentVersion: string,
  agentPath: string,
  confirmation: string,
});
const isInstalled = object<Extract<InstallAgentDto, { outcome: "installed" }>>({
  outcome: oneOf("installed"), environment: isEnvironmentEntry,
});
const isInstallAgent: Guard<InstallAgentDto> = (value): value is InstallAgentDto =>
  isInstallPlan(value) || isInstalled(value);

const isReason = object<ReasonDto>({ reason: { optional: string } });
const isWorktree = object<WorktreeDto>({
  path: isPath,
  head: { optional: string },
  branch: { optional: string },
  kind: oneOf("main", "linked", "bare"),
  detached: boolean,
  locked: { optional: isReason },
  prunable: { optional: isReason },
  existsOnDisk: boolean,
  isSelectedRoot: boolean,
});

const isNamedHead = object<Extract<BranchHeadDto, { kind: "named" }>>({
  kind: oneOf("named"), name: string,
});
const isOtherHead = object<Exclude<BranchHeadDto, { kind: "named" }>>({
  kind: oneOf("detached", "unknown"),
});
const isHead: Guard<BranchHeadDto> = (value): value is BranchHeadDto =>
  isNamedHead(value) || isOtherHead(value);

const isAheadBehind = object<AheadBehindDto>({ ahead: u32, behind: u32 });
const isBranch = object<BranchDto>({
  oid: { optional: string },
  head: isHead,
  upstream: { optional: string },
  aheadBehind: { optional: isAheadBehind },
});

const isChange = object<FileChangeDto>({
  path: isPath,
  kind: oneOf(...fileChangeKinds),
  originalPath: { optional: isPath },
});
const isConflict = object<ConflictDto>({ path: isPath, kind: oneOf(...conflictKinds) });
const isGroups = object<GroupsDto>({
  staged: arrayOf(isChange),
  unstaged: arrayOf(isChange),
  untracked: arrayOf(isPath),
  conflicted: arrayOf(isConflict),
});
const isStatus = object<WorktreeStatusDto>({ branch: isBranch, groups: isGroups, worktree: isWorktree });
const nonnegativeInteger: Guard<number> = (value): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
const isPatchHunk = object<PatchHunkDto>({
  oldStart: nonnegativeInteger, oldLines: nonnegativeInteger,
  newStart: nonnegativeInteger, newLines: nonnegativeInteger, text: string,
});
const isPatch = object<Extract<DiffContentDto, { kind: "patch" }>>({
  kind: oneOf("patch"), header: string, hunks: arrayOf(isPatchHunk),
});
const isUntrackedDiff = object<Extract<DiffContentDto, { kind: "untracked" }>>({
  kind: oneOf("untracked"), text: string,
});
const isUnavailableDiff = object<Extract<DiffContentDto, { kind: "unavailable" }>>({
  kind: oneOf("unavailable"),
  reason: oneOf("binary", "nonUtf8", "tooLarge", "noPatch", "unsupported", "unreadable"),
});
const isDiffContent: Guard<DiffContentDto> = (value): value is DiffContentDto =>
  isPatch(value) || isUntrackedDiff(value) || isUnavailableDiff(value);
const isDiff = object<WorktreeDiffDto>({
  side: oneOf("staged", "unstaged", "untracked"), path: isPath,
  originalPath: { optional: isPath }, content: isDiffContent,
  hunkReview: { optional: string },
});
const isWorktreeDiff: Guard<WorktreeDiffDto> = (value): value is WorktreeDiffDto =>
  isDiff(value) && (value.hunkReview === undefined || value.content.kind === "patch");

const isStageWait = object<StageLockDto>({
  attempt: u32, max: u32, path: string,
});
const isStageWriteLocked = object<Extract<StageEventDto, { event: "writeLocked" }>>({
  event: oneOf("writeLocked"), path: string,
});
const isStageChanged = object<Extract<StageEventDto, { event: "changed" }>>({
  event: oneOf("changed"), path: isPath,
});
const isStageLock: Guard<StageLockDto> = (value): value is StageLockDto =>
  isStageWait(value) && value.attempt >= 1 && value.attempt <= value.max;
const isStageEvent: Guard<StageEventDto> = (value): value is StageEventDto =>
  isStageChanged(value) || isStageWriteLocked(value) || isStageLock(value);

export const parseWorktreeDiffDto = (value: unknown): WorktreeDiffDto =>
  parse(value, isWorktreeDiff, "WorktreeDiffDto");
export const parseStageEventDto = (value: unknown): StageEventDto =>
  parse(value, isStageEvent, "StageEventDto");

export const parseDiscardLockDto = (value: unknown): StageLockDto =>
  parse(value, isStageLock, "DiscardLockDto");

const isDiscardAction = oneOf(
  "restoreHead", "deleteStagedNew", "deleteUntracked", "reverseUnstagedHunk", "reverseStagedHunk",
);
const isDiscardPreview = object<DiscardPreviewDto>({
  worktree: isPath,
  steps: arrayOf(object<DiscardPreviewDto["steps"][number]>({
    action: isDiscardAction, args: arrayOf(string), paths: arrayOf(isPath), patch: { optional: string },
  })),
  excludedNewFiles: arrayOf(isPath),
  recoveryUnavailableReason: string,
  review: string,
});
const observedChange: Guard<boolean | null> = (value): value is boolean | null =>
  value === null || boolean(value);
const isDiscardResult = object<DiscardResultDto>({
  effects: arrayOf(object<DiscardResultDto["effects"][number]>({
    path: isPath, indexChanged: observedChange, worktreeChanged: observedChange,
  })),
  unattemptedPaths: arrayOf(isPath),
  failure: { optional: object<NonNullable<DiscardResultDto["failure"]>>({
    action: isDiscardAction, code: oneOf(...ipcErrorCodes), message: string,
  }) },
});
export const parseDiscardPreviewDto = (value: unknown): DiscardPreviewDto =>
  parse(value, isDiscardPreview, "DiscardPreviewDto");
export const parseDiscardResultDto = (value: unknown): DiscardResultDto =>
  parse(value, isDiscardResult, "DiscardResultDto");

const isError = object<IpcError>({ code: oneOf(...ipcErrorCodes), message: string });

const i32: Guard<number> = (value): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= -0x8000_0000 && value <= 0x7fff_ffff;
const count: Guard<number> = (value): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0;

const isRecentRepository = object<RecentRepositoryDto>({
  name: string, environment: isEnvironment, path: isPath, lastOpenedAt: count,
});

const isStagedCounts = object<StagedCountsDto>({
  total: count, added: count, modified: count, deleted: count, renamed: count, copied: count, typeChanged: count,
});
const isStagedSummary = object<StagedSummaryDto>({ files: arrayOf(isChange), counts: isStagedCounts });
const isTip = object<TipCommitDto>({ sha: string, subject: string, body: string, published: boolean });
const isReadyIdentity = object<Extract<IdentityDto, { status: "ok" }>>({
  status: oneOf("ok"), name: string, email: string,
});
const isUnsetIdentity = object<Extract<IdentityDto, { status: "unset" }>>({
  status: oneOf("unset"), code: oneOf("identity_unset"), message: string, missingName: boolean, missingEmail: boolean,
});
const isIdentity: Guard<IdentityDto> = (value): value is IdentityDto =>
  isReadyIdentity(value) || isUnsetIdentity(value);
const isKnownFormat = object<Extract<GpgFormatDto, { kind: "openpgp" | "x509" | "ssh" }>>({
  kind: oneOf("openpgp", "x509", "ssh"),
});
const isOtherFormat = object<Extract<GpgFormatDto, { kind: "other" }>>({ kind: oneOf("other"), value: string });
const isGpgFormat: Guard<GpgFormatDto> = (value): value is GpgFormatDto =>
  isKnownFormat(value) || isOtherFormat(value);
const isSigning = object<SigningConfigDto>({ gpgsign: boolean, format: isGpgFormat, hasSigningKey: boolean });
const isCommitContext = object<CommitContextDto>({
  branch: isBranch,
  staged: isStagedSummary,
  tip: { optional: isTip },
  identity: isIdentity,
  signing: isSigning,
  snapshotToken: string,
});
const isCommitPreview = object<CommitPreviewDto>({ command: string, message: string });
const isCommitStarted = object<CommitStartedDto>({ operationId: string });

const isCommitHead: Guard<HeadDto> = (value): value is HeadDto =>
  object<Extract<HeadDto, { state: "commit" }>>({ state: oneOf("commit"), oid: string })(value) ||
  object<Exclude<HeadDto, { state: "commit" }>>({ state: oneOf("unborn", "unreadable") })(value);
const isOutputTail = object<OutputTailDto>({ stdout: string, stderr: string, truncated: boolean });
const isHeadSnapshot = object<HeadSnapshotDto>({ head: isHead, oid: { optional: string } });
const isDrift = object<SnapshotDriftDto>({
  head: { optional: object<NonNullable<SnapshotDriftDto["head"]>>({ before: isHeadSnapshot, after: isHeadSnapshot }) },
  stagedAdded: arrayOf(isPath),
  stagedRemoved: arrayOf(isPath),
  stagedChanged: arrayOf(isPath),
});
const isFinal: Guard<CommitFinalDto> = (value): value is CommitFinalDto =>
  object<Extract<CommitFinalDto, { outcome: "committed" }>>({
    outcome: oneOf("committed"), head: isCommitHead, cancelIncomplete: boolean, treeCheckFailed: boolean,
  })(value) ||
  object<Extract<CommitFinalDto, { outcome: "failed" }>>({
    outcome: oneOf("failed"), code: { optional: i32 }, output: isOutputTail,
  })(value) ||
  object<Extract<CommitFinalDto, { outcome: "cancelled" | "cancelIncomplete" }>>({
    outcome: oneOf("cancelled", "cancelIncomplete"), head: isCommitHead, headMoved: { optional: boolean },
    indexChanged: { optional: boolean },
  })(value) ||
  object<Extract<CommitFinalDto, { outcome: "rewordChangedTree" }>>({
    outcome: oneOf("rewordChangedTree"), newHead: string,
  })(value) ||
  object<Extract<CommitFinalDto, { outcome: "error" }>>({
    outcome: oneOf("error"),
    code: oneOf(...ipcErrorCodes),
    message: string,
    lockPath: { optional: string },
    drift: { optional: isDrift },
  })(value);
const isCommitEvent: Guard<CommitEventDto> = (value): value is CommitEventDto =>
  object<Extract<CommitEventDto, { event: "output" }>>({
    event: oneOf("output"), seq: count, stream: oneOf("stdout", "stderr"), text: string,
  })(value) ||
  object<Extract<CommitEventDto, { event: "outputCapped" }>>({ event: oneOf("outputCapped"), limitBytes: count })(value) ||
  object<Extract<CommitEventDto, { event: "waitingForLock" }>>({
    event: oneOf("waitingForLock"), attempt: u32, max: u32, path: string,
  })(value) ||
  object<Extract<CommitEventDto, { event: "finished" }>>({ event: oneOf("finished"), result: isFinal })(value);

export const parseCommitContextDto = (value: unknown): CommitContextDto =>
  parse(value, isCommitContext, "CommitContextDto");
export const parseCommitPreviewDto = (value: unknown): CommitPreviewDto =>
  parse(value, isCommitPreview, "CommitPreviewDto");
export const parseCommitStartedDto = (value: unknown): CommitStartedDto =>
  parse(value, isCommitStarted, "CommitStartedDto");
export const parseCommitEventDto = (value: unknown): CommitEventDto =>
  parse(value, isCommitEvent, "CommitEventDto");
export const parseRepositoryDto = (value: unknown): RepositoryDto =>
  parse(value, isRepository, "RepositoryDto");
export const parseOpenRepositoryDto = (value: unknown): OpenRepositoryDto =>
  parse(value, isOpenRepository, "OpenRepositoryDto");
export const parseLocationCheckDto = (value: unknown): LocationCheckDto =>
  parse(value, isLocationCheck, "LocationCheckDto");
export const parseRecentRepositoryDto = (value: unknown): RecentRepositoryDto =>
  parse(value, isRecentRepository, "RecentRepositoryDto");
export const parseRecentRepositoryList = (value: unknown): RecentRepositoryDto[] => {
  if (!Array.isArray(value)) throw new TypeError("Invalid IPC recent repository list");
  return Array.from(value, parseRecentRepositoryDto);
};
export const parseWorktreeDto = (value: unknown): WorktreeDto =>
  parse(value, isWorktree, "WorktreeDto");
export const parseWorktreeStatusDto = (value: unknown): WorktreeStatusDto =>
  parse(value, isStatus, "WorktreeStatusDto");
export const parseIpcError = (value: unknown): IpcError =>
  parse(value, isError, "IpcError");

const isClonePlan = object<ClonePlanDto>({ parent: string, folder: string, url: string });
const isCloneStarted = object<CloneStartedDto>({ operationId: string });

const isPartialDestination = object<Extract<DestinationAfterDto, { state: "partial" }>>({
  state: oneOf("partial"), entries: count, cleanupError: string,
});
const isOtherDestination = object<Exclude<DestinationAfterDto, { state: "partial" }>>({
  state: oneOf("nothing", "emptyDirectory", "cloned"),
});
const isDestination: Guard<DestinationAfterDto> = (value): value is DestinationAfterDto =>
  isPartialDestination(value) || isOtherDestination(value);

const isSshKey = object<SshKeyDto>({ keyType: string, fingerprintSha256: string });
// A port as the URL named it: 1 to 65535, never 0.
const port: Guard<number> = (value): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= 0xffff;

const isHostKeyReport = object<HostKeyReportDto>({
  host: string,
  port,
  user: { optional: string },
  state: oneOf("known", "unknown", "changed"),
  keys: arrayOf(isSshKey),
  environment: isEnvironment,
  knownHosts: { optional: isPath },
});

const cloneInputsShape = { plan: isClonePlan, destination: isPath, disk: isDestination } satisfies Shape<CloneInputsDto>;

// The state decides what comes with it: only a finished clone has a repository, and a failure keeps
// every input of the retry.
const isCloneFinal: Guard<CloneFinalDto> = (value): value is CloneFinalDto =>
  object<Extract<CloneFinalDto, { outcome: "cloned" }>>({
    outcome: oneOf("cloned"), repository: isRepository, destination: isPath,
  })(value) ||
  object<Extract<CloneFinalDto, { outcome: "hostKeyRequired" | "hostKeyChanged" }>>({
    outcome: oneOf("hostKeyRequired", "hostKeyChanged"), report: isHostKeyReport,
  })(value) ||
  object<Extract<CloneFinalDto, { outcome: "failed" }>>({
    outcome: oneOf("failed"),
    code: oneOf(...cloneFailureCodes),
    exitCode: { optional: i32 },
    output: isOutputTail,
    ...cloneInputsShape,
  })(value) ||
  object<Extract<CloneFinalDto, { outcome: "cancelled" | "cancelIncomplete" }>>({
    outcome: oneOf("cancelled", "cancelIncomplete"),
    ...cloneInputsShape,
  })(value) ||
  object<Extract<CloneFinalDto, { outcome: "error" }>>({
    outcome: oneOf("error"), code: oneOf(...ipcErrorCodes), message: string,
  })(value);

const isCloneEvent: Guard<CloneEventDto> = (value): value is CloneEventDto =>
  object<Extract<CloneEventDto, { event: "output" }>>({
    event: oneOf("output"), seq: count, stream: oneOf("stdout", "stderr"), text: string,
  })(value) ||
  object<Extract<CloneEventDto, { event: "outputCapped" }>>({ event: oneOf("outputCapped"), limitBytes: count })(value) ||
  object<Extract<CloneEventDto, { event: "phase" }>>({
    event: oneOf("phase"),
    phase: oneOf("counting", "compressing", "receiving", "resolvingDeltas", "updatingFiles"),
    percent: u8,
    done: { optional: count },
    total: { optional: count },
  })(value) ||
  object<Extract<CloneEventDto, { event: "finished" }>>({ event: oneOf("finished"), result: isCloneFinal })(value);

const isAcceptHostKey: Guard<AcceptHostKeyDto> = (value): value is AcceptHostKeyDto =>
  object<Extract<AcceptHostKeyDto, { outcome: "written" }>>({ outcome: oneOf("written"), path: isPath })(value) ||
  object<Extract<AcceptHostKeyDto, { outcome: "alreadyKnown" }>>({ outcome: oneOf("alreadyKnown") })(value) ||
  object<Extract<AcceptHostKeyDto, { outcome: "refused" }>>({
    outcome: oneOf("refused"), code: oneOf(...ipcErrorCodes), message: string,
  })(value);

export const parseClonePlanDto = (value: unknown): ClonePlanDto =>
  parse(value, isClonePlan, "ClonePlanDto");
export const parseCloneStartedDto = (value: unknown): CloneStartedDto =>
  parse(value, isCloneStarted, "CloneStartedDto");
export const parseCloneEventDto = (value: unknown): CloneEventDto =>
  parse(value, isCloneEvent, "CloneEventDto");
export const parseHostKeyReportDto = (value: unknown): HostKeyReportDto =>
  parse(value, isHostKeyReport, "HostKeyReportDto");
export const parseAcceptHostKeyDto = (value: unknown): AcceptHostKeyDto =>
  parse(value, isAcceptHostKey, "AcceptHostKeyDto");
export const parseEnvironmentEntryDto = (value: unknown): EnvironmentEntryDto =>
  parse(value, isEnvironmentEntry, "EnvironmentEntryDto");
export const parseEnableEnvironmentDto = (value: unknown): EnableEnvironmentDto =>
  parse(value, isEnableEnvironment, "EnableEnvironmentDto");
export const parseInstallAgentDto = (value: unknown): InstallAgentDto =>
  parse(value, isInstallAgent, "InstallAgentDto");
