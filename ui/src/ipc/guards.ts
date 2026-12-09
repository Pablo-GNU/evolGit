import {
  conflictKinds,
  fileChangeKinds,
  ipcErrorCodes,
  type AgentStatusDto,
  type AheadBehindDto,
  type BranchDto,
  type BranchHeadDto,
  type ConflictDto,
  type EnableEnvironmentDto,
  type EnvironmentDto,
  type EnvironmentEntryDto,
  type FileChangeDto,
  type GitDto,
  type GroupsDto,
  type InstallAgentDto,
  type IpcError,
  type LocationDto,
  type PathDto,
  type ReasonDto,
  type RepositoryDto,
  type WarningDto,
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

const isRepository = object<RepositoryDto>({
  id: string,
  root: isPath,
  commonDir: isPath,
  kind: oneOf("normal", "bare"),
  isLinkedWorktree: boolean,
  location: isLocation,
  environment: isEnvironment,
  warnings: arrayOf(isWarning),
  git: isGit,
});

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
const isError = object<IpcError>({ code: oneOf(...ipcErrorCodes), message: string });

export const parseRepositoryDto = (value: unknown): RepositoryDto =>
  parse(value, isRepository, "RepositoryDto");
export const parseWorktreeDto = (value: unknown): WorktreeDto =>
  parse(value, isWorktree, "WorktreeDto");
export const parseWorktreeStatusDto = (value: unknown): WorktreeStatusDto =>
  parse(value, isStatus, "WorktreeStatusDto");
export const parseIpcError = (value: unknown): IpcError =>
  parse(value, isError, "IpcError");
export const parseEnvironmentEntryDto = (value: unknown): EnvironmentEntryDto =>
  parse(value, isEnvironmentEntry, "EnvironmentEntryDto");
export const parseEnableEnvironmentDto = (value: unknown): EnableEnvironmentDto =>
  parse(value, isEnableEnvironment, "EnableEnvironmentDto");
export const parseInstallAgentDto = (value: unknown): InstallAgentDto =>
  parse(value, isInstallAgent, "InstallAgentDto");
