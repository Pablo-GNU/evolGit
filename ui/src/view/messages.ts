import type { IpcError, WarningDto } from "../ipc/types";

export interface ErrorMessage { title: string; detail: string; hint?: string; command?: string }
export interface LocationBanner { id: WarningDto["code"]; message: string }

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
};

export function errorMessage(error: IpcError, path?: string): ErrorMessage {
  const entry = Object.hasOwn(messages, error.code) ? messages[error.code] : undefined;
  if (!entry) return { title: "Something went wrong", detail: error.message };
  const { detail, ...rest } = entry(error, path);
  return { ...rest, detail: detail ?? error.message };
}

export function locationBanners(warnings: WarningDto[]): LocationBanner[] {
  return warnings.map((warning) => ({
    id: warning.code,
    message: warning.code === "wsl_unc_path"
      ? `This repository is in a WSL distribution (${warning.distro}). EvolGit opens it with Windows Git for now; WSL support arrives later.`
      : "This repository is on a Windows drive mounted in WSL. Git may be slow here.",
  }));
}
