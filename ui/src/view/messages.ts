import type { EnvironmentDto, IpcError, WarningDto } from "../ipc/types";

export interface ErrorMessage { title: string; detail: string; hint?: string; command?: string }
// `enable` is the distribution the banner offers to enable (D8 2).
export interface LocationBanner { id: WarningDto["code"]; message: string; enable?: string }

type Entry = (error: IpcError, path: string | undefined) => Omit<ErrorMessage, "title" | "detail"> & { title: string; detail?: string };

// Quote for the shell the user will paste into: double quotes and forward slashes for Windows-style paths.
// Git only accepts a UNC path in safe.directory behind a `%(prefix)/` marker; single quotes keep it literal in PowerShell.
export function safeDirectoryCommand(path: string): string {
  if (/^\\\\|^\/\//.test(path)) {
    const unc = path.replaceAll("\\", "/").replaceAll("'", "''");
    return `git config --global --add safe.directory '%(prefix)/${unc}'`;
  }
  const windows = /^[A-Za-z]:|^\\\\|^\/\//.test(path) || path.includes("\\");
  const quoted = windows ? `"${path.replaceAll("\\", "/")}"` : `'${path.replaceAll("'", "'\\''")}'`;
  return `git config --global --add safe.directory ${quoted}`;
}

const messages: Record<string, Entry> = {
  invalid_path: () => ({ title: "Invalid path", hint: "Enter the absolute path of a folder." }),
  git_missing: () => ({
    title: "Git was not found",
    hint: "Install Git, make sure it is on your PATH, then restart EvolGit.",
  }),
  git_too_old: (error) => {
    const match = /^Git (\S+) or newer is required; found (.+)$/.exec(error.message);
    return {
      title: "Git is too old",
      ...(match && { detail: `EvolGit needs Git ${match[1]} or newer; found ${match[2]}.` }),
      hint: "Update Git, then restart EvolGit.",
    };
  },
  not_a_repository: () => ({
    title: "Not a Git repository",
    hint: "Choose a folder that is a repository or one of its worktrees.",
  }),
  dubious_ownership: (_error, path) => ({
    title: "Git does not trust this repository",
    hint: "The folder belongs to another user. If you trust it, copy this command into a terminal and run it yourself; EvolGit does not run it.",
    command: safeDirectoryCommand(path ?? "<path>"),
  }),
  path_outside_repository: () => ({
    title: "Path is outside this repository",
    hint: "Pick a worktree from the list.",
  }),
  bare_repository_has_no_work_tree: () => ({
    title: "A bare repository has no working tree",
    hint: "Select a linked worktree to see its changes.",
  }),
  worktree_missing: () => ({
    title: "Worktree directory is unavailable",
    hint: "Check that the drive is connected. EvolGit is read-only; to drop a stale record run git worktree prune yourself.",
  }),
  git_failed: () => ({ title: "Git command failed" }),
  timeout: () => ({ title: "Git took too long", hint: "Try Refresh. Large repositories and network drives can be slow." }),
  output_too_large: () => ({ title: "Git output was too large" }),
  parse_error: () => ({ title: "Could not read Git output" }),
  unknown_repository: () => ({ title: "Repository is no longer open", hint: "Open the repository again." }),
  internal_error: () => ({ title: "Unexpected error" }),
  wsl_unavailable: () => ({
    title: "WSL is not available",
    hint: "Install or enable WSL, then restart EvolGit.",
  }),
  wsl_list_failed: () => ({
    title: "WSL could not list your distributions",
    hint: "Check that WSL works: run wsl --list --verbose in a terminal, then use Rescan in Settings › SSH & Environments.",
  }),
  distro_not_found: () => ({
    title: "The WSL distribution was not found",
    hint: "Check the distribution name and that it still exists, then try again.",
  }),
  agent_not_installed: () => ({
    title: "The EvolGit agent is not installed",
    hint: "Use Install agent for this distribution in Settings › SSH & Environments, then open the repository again.",
  }),
  agent_failed: () => ({
    title: "The EvolGit agent stopped working",
    hint: "Open the repository again: the agent session ended and the open repository cannot reuse it. If it keeps failing, check that the distribution starts.",
  }),
  linux_path_on_windows: () => ({
    title: "Linux paths need their WSL location",
    hint: "On Windows, write the path as \\\\wsl.localhost\\<distribution>\\home\\... (for example \\\\wsl.localhost\\Debian\\home\\you\\repo) and enable that distribution first.",
  }),
  protocol_mismatch: () => ({
    title: "The EvolGit agent is out of date",
    hint: "Use Reinstall agent for this distribution in Settings › SSH & Environments, then open the repository again.",
  }),
  response_too_large: () => ({
    title: "The result is too large to show",
    hint: "This request returned too much data for EvolGit to show at once. The other repositories of this distribution are still open and keep working.",
  }),
  // Each `git config` command of the message goes on a line of its own.
  identity_unset: (error) => ({
    title: "Git does not know who you are",
    detail: error.message.replaceAll(" git config ", "\ngit config "),
    hint: "Git has no user.name or user.email in this repository's environment, so it cannot record an author. Run the commands in the details there (EvolGit does not run them), then review the commit again.",
  }),
  invalid_commit_plan: () => ({
    title: "The commit cannot be made as written",
    hint: "Fix the commit message or the co-authors named in the details, then commit again. Nothing was run.",
  }),
  stale_snapshot: () => ({
    title: "The staged changes changed",
    hint: "HEAD or the staged files are not what you reviewed. Nothing was committed: review the staged changes again, then commit.",
  }),
  index_locked: () => ({
    title: "Another Git process is using this repository",
    hint: "Git's index.lock is still there after several attempts. EvolGit does not remove it: wait for the other Git process to finish (or close the tool that runs it), then retry.",
  }),
  commit_busy: () => ({
    title: "A commit is already running",
    hint: "Wait for it to finish, or cancel it, before starting another commit in this repository.",
  }),
  wsl_commit_unavailable: () => ({
    title: "Enable this WSL distribution to commit here",
    hint: "This repository is on a WSL distribution that is not enabled for EvolGit, and EvolGit will not run Windows Git on a WSL path. Enable the distribution in Settings, under SSH & Environments, then try again.",
  }),
  unknown_operation: () => ({
    title: "That commit is no longer running",
    hint: "It already finished, so there is nothing to cancel. Its result was reported when it ended.",
  }),
  tool_owned_distribution: () => ({
    title: "This distribution belongs to another tool",
    hint: "Docker Desktop and Rancher Desktop keep their distributions for themselves, so EvolGit cannot use them. Enable one of your own distributions instead.",
  }),
};

export function errorMessage(error: IpcError, path?: string): ErrorMessage {
  const entry = Object.hasOwn(messages, error.code) ? messages[error.code] : undefined;
  if (!entry) return { title: "Something went wrong", detail: error.message };
  const { detail, ...rest } = entry(error, path);
  return { ...rest, detail: detail ?? error.message };
}

const slowMount = "This repository is on a Windows drive mounted in WSL. Git may be slow here.";

// `enabled` lists the distributions known to be enabled now. A repository the agent serves has no
// WslUncPath note (D8 3); one that Windows Git reads over a distribution that is not enabled offers to enable it.
export function locationBanners(
  warnings: WarningDto[],
  environment: EnvironmentDto,
  enabled: readonly string[],
): LocationBanner[] {
  const banners: LocationBanner[] = [];
  for (const warning of warnings) {
    if (warning.code === "slow_windows_mount") {
      banners.push({ id: warning.code, message: slowMount });
    } else if (environment.kind === "native") {
      const { distro } = warning;
      const already = enabled.some((name) => name.toLowerCase() === distro.toLowerCase());
      banners.push(already
        ? { id: warning.code, message: `${distro} is now enabled. Open this repository again to read it through its agent.` }
        : {
          id: warning.code, enable: distro,
          message: `This repository is in the WSL distribution ${distro}, which is not enabled. EvolGit opens it with Windows Git over the network path, which is slow and can need a safe.directory exception.`,
        });
    }
  }
  return banners;
}
