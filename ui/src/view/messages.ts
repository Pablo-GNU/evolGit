import type { EnvironmentDto, IpcError, WarningDto } from "../ipc/types";
import { environmentLabel } from "./environments";

export interface ErrorMessage { title: string; detail: string; hint?: string; command?: string }
// An Open-flow message may also offer the board's themed "Enable in Settings" link of #open-validation.
interface OpenErrorMessage extends ErrorMessage { settings?: true }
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
  stage_unreadable: () => ({ title: "Cannot read a staging target" }),
  write_busy: () => ({
    title: "Another write is already running",
    hint: "Wait for it to finish, then review the changes again before retrying.",
  }),
  index_refresh_failed: () => ({
    title: "The index changed, but its status could not be refreshed",
    hint: "Refresh the worktree and review what is staged before taking another action.",
  }),
  discard_unavailable: () => ({ title: "Discard is unavailable" }),
  discard_missing_capability: () => ({
    title: "Git lacks the required Discard capability",
    hint: "Update Git in this repository's environment, then reopen the repository.",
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
  // The clone and its host key. A failed clone's own output stays the detail; these say what it means
  // and what to do, and a clone never trusts a host key on its own (D11).
  invalid_clone_plan: () => ({
    title: "The clone cannot be made as written",
    hint: "Check the source URL and the destination folder name, then clone again. Nothing was run and nothing was written.",
  }),
  clone_busy: () => ({
    title: "A clone into this folder is already running",
    hint: "Wait for it to finish, or stop it, before starting another clone into the same destination.",
  }),
  clone_in_distribution_unavailable: () => ({
    title: "Enable this WSL distribution to clone into it",
    hint: "A clone into a distribution runs that distribution's own Git, and EvolGit will not run Windows Git on a WSL path. Enable the distribution in Settings, under SSH & Environments, then try again.",
  }),
  clone_authentication_failed: () => ({
    title: "Git could not sign in to the source",
    hint: "The credentials of this environment were refused or missing, and EvolGit cannot ask for them. Nothing was cloned: fix the credentials (or use an SSH URL whose key this environment has) and try again.",
  }),
  clone_network_unreachable: () => ({
    title: "The source could not be reached",
    hint: "Check the network, the host name and any proxy, then try again. Nothing was cloned.",
  }),
  clone_repository_not_found: () => ({
    title: "The source has no such repository",
    hint: "Check the owner, the repository name and the URL's spelling. Nothing was cloned.",
  }),
  clone_destination_not_empty: () => ({
    title: "The folder already has something in it",
    hint: "EvolGit never overwrites or merges into an existing folder. Choose a folder name that does not exist yet, or empty that one yourself.",
  }),
  clone_failed: () => ({
    title: "The clone could not be made",
    hint: "Git refused; the output says why. The destination was left as it was, so trying again is safe.",
  }),
  clone_cancelled: () => ({
    title: "The clone was stopped",
    hint: "What the clone had written was removed and the destination is as it was, so trying again is safe.",
  }),
  clone_host_key_unknown: () => ({
    title: "Git does not trust this host key",
    hint: "This environment has never confirmed this host's key. Clone again to see its fingerprint and decide, or check the server's key out of band first.",
  }),
  clone_host_key_changed: () => ({
    title: "The host key changed",
    hint: "This environment knows a different key for that host, which can mean the server was replaced or that someone is intercepting the connection. EvolGit never replaces it: nothing was written and nothing was cloned.",
  }),
  clone_host_key_check_failed: () => ({
    title: "The host key could not be checked",
    hint: "EvolGit could not read the presented key with this environment's own OpenSSH tools. Check that ssh and ssh-keyscan are installed and usable there; nothing was cloned.",
  }),
  clone_host_key_external_trust_required: () => ({
    title: "Trust this host outside EvolGit",
    hint: "Use Git’s configured SSH command to verify and trust the host outside EvolGit, then retry the clone.",
  }),
  clone_host_key_git_config_unreadable: () => ({
    title: "Git’s SSH configuration could not be read",
    hint: "Check that Git runs and its configuration files are readable and valid, then accept the host key again.",
  }),
  clone_host_key_review_stale: () => ({
    title: "The host-key review is out of date",
    hint: "Retry the clone to review the fingerprint again. If separate reviews conflict, restart EvolGit before retrying.",
  }),
  clone_host_key_fingerprint_mismatch: () => ({
    title: "The host key is not the one you saw",
    hint: "The key this environment presents now differs from the fingerprint you accepted, so nothing was written. Check the server, then clone again and confirm the key you are shown.",
  }),
  clone_host_key_write_failed: () => ({
    title: "The host key could not be saved",
    hint: "known_hosts in this environment could not be written, so the key is not trusted and nothing was cloned. Check the file's permissions, then accept the key again.",
  }),
};

export function errorMessage(error: IpcError, path?: string): ErrorMessage {
  const entry = Object.hasOwn(messages, error.code) ? messages[error.code] : undefined;
  if (!entry) return { title: "Something went wrong", detail: error.message };
  const { detail, ...rest } = entry(error, path);
  return { ...rest, detail: detail ?? error.message };
}

export function agentRepairFeedback(name: string, action: "Install agent" | "Reinstall agent", error?: IpcError) {
  if (!error) return { notice: `Agent installed in ${name}.` };
  if (action === "Reinstall agent") {
    // The binary may already be on disk while the previous session is still running.
    return {
      notice: `Agent reinstall did not complete in ${name}.`,
      error: { title: "Could not reinstall the EvolGit agent", detail: error.message },
    };
  }
  return { notice: `The agent was not installed in ${name}.`, error: errorMessage(error) };
}

// The distribution a `\\wsl.localhost\<distro>\…` or `\\wsl$\<distro>\…` path names, however many separators follow
// the host (the backend accepts the doubled spelling).
const wslDistro = (path: string | undefined): string | undefined =>
  /^\\\\wsl(?:\.localhost|\$)\\+([^\\/]+)/i.exec(path ?? "")?.[1];

type OpenEntry = (error: IpcError, path: string | undefined) =>
  { title: string; detail?: string; hint?: string; command?: string; settings?: true };

// The Open flow words the codes it shares with the commit path its own way (S2): a path in a distribution that is not
// enabled is the board's "Distribution not enabled" state there, never a commit that cannot be made, and
// #open-validation offers Enable in Settings. Every other code keeps `errorMessage`'s words.
const openMessages: Record<string, OpenEntry> = {
  wsl_commit_unavailable: (_error, path) => {
    const distro = wslDistro(path);
    return {
      title: distro
        ? `${environmentLabel({ kind: "wsl", distro }, "")} is not enabled.`
        : "This WSL distribution is not enabled.",
      detail: "The path is in a WSL distribution that is not enabled for EvolGit, so nothing was opened.",
      hint: "Enable the distribution in Settings, under SSH & Environments, then open the repository again. EvolGit never opens a distribution's files with Windows Git.",
      settings: true,
    };
  },
};

// What the Open flow says about a refused path (the check's failure, or an Open that failed): the same message as
// everywhere else, except where the board words the refusal for Open.
export function openErrorMessage(error: IpcError, path?: string): OpenErrorMessage {
  const entry = Object.hasOwn(openMessages, error.code) ? openMessages[error.code] : undefined;
  if (!entry) return errorMessage(error, path);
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
