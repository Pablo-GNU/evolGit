# EvolGit — first implementation slice: local worktrees
Scope: open and inspect local Git worktrees on native Windows and Linux; no repository writes, hosted accounts, or WSL agent in this slice.
Resume: follow [the technical plan](evolgit.md#technical-plan) and use the read-only Workbench prototype as the UI contract. This is a tracking document; implementation is pending.

## Specs
- <a id="s1"></a>S1 — Plan scope: “open an existing repository, list its worktrees, and inspect staged, unstaged, untracked, and conflicted files in the selected worktree. Prove this read-only flow on native Windows and Linux first, then run the same contract through the WSL agent. No hosted account is needed for local Git.”
- <a id="s2"></a>S2 — Git engine: “Use the installed Git CLI. Invoke it with argument arrays and an explicit repository/worktree context, never by running preview text through a shell. Parse `git worktree list --porcelain -z` and `git status --porcelain=v2 -z`, including detached/locked/prunable records, rename pairs, worktree paths, and unusual filename bytes. Report missing capabilities instead of guessing from human-readable output.”
- <a id="s3"></a>S3 — IPC boundary: “Pass typed requests to Rust; do not expose a general shell, filesystem, or network bridge.” “validate repository, ref, and path inputs again in Rust.”
- <a id="s4"></a>S4 — Read-only: “this slice never mutates a repository (no stage, commit, checkout, fetch).”
- <a id="s5"></a>S5 — Design source: “the UI of this slice follows `design/evolgit-desktop/01-workbench.html` (worktree list, changes grouped as staged/unstaged/untracked/conflicted, theme tokens) read-only subset only.”

## Tasks
- T1 · [S2](#s2), [S3](#s3) · pending · Scaffold root `Cargo.toml`, `crates/evolgit-git` and `crates/evolgit-core` with empty modules and one smoke test each; add rustfmt/clippy config, `.gitignore` for `target` and `node_modules`, and a README with Linux and Windows build/test commands; `cargo test --workspace` passes · route: writer · commit: not created.
- T2 · [S2](#s2) · pending · Parse `git worktree list --porcelain -z`: main, linked, bare, detached, locked with reason, and prunable with reason; paths with spaces, newlines, and non-UTF-8 bytes; fixture tests (RED first) · route: writer · commit: not created.
- T3 · [S2](#s2) · pending · Parse `git status --porcelain=v2 -z --branch`: ordinary, renamed/copied pairs, unmerged `u` records with stage modes, untracked, ignored off, and branch headers (oid, head, upstream, ahead/behind); return typed staged, unstaged, untracked, and conflicted groups; fixture tests (RED first) · route: writer · commit: not created.
- T4 · [S2](#s2), [S4](#s4) · pending · Run Git using argument arrays, explicit `-C <worktree>`, `--no-optional-locks`, and a sanitised environment (`LC_ALL=C`, `GIT_TERMINAL_PROMPT=0`, no pager); enforce a timeout and output size cap; probe `git --version`, check the minimum version, and report missing Git as a typed error; integration tests against disposable repositories using real Git · route: writer · commit: not created.
- T5 · [S1](#s1), [S2](#s2), [S4](#s4) · pending · Implement the repository service in `evolgit-core`: `open_repository(path)` validates main, linked, or bare repositories, resolves the top-level where applicable and the common directory, and normalises the path; `list_worktrees` and `worktree_status(worktree path)` return typed DTOs and typed errors (not a repository, Git missing, path outside, worktree prunable or missing); integration tests with real Git, including linked worktrees and conflicts · route: writer · commit: not created.
- T6 · [S3](#s3) · pending · Scaffold Tauri 2 in `src-tauri` with IPC commands `open_repository`, `list_worktrees`, and `worktree_status`; use a strict capability allowlist (no shell, filesystem, or HTTP plugins), revalidate inputs in Rust, and map errors to stable codes; run `cargo test` for command handlers without a GUI · route: writer · commit: not created.
- T7 · [S5](#s5) · pending · Scaffold Vite and TypeScript in `ui/`; copy the prototype’s theme tokens (EvolGit default and Catppuccin variants through the same runtime); render the worktree sidebar and the selected worktree’s grouped changes and upstream state from IPC; use the prototype’s wording for empty/error states, provide keyboard navigation in both lists, and use a typed IPC client; test the view-model code with Vitest · route: writer · commit: not created.
- T8 · [S1](#s1) · pending · Verify the read-only flow on native Linux with real Git (disposable repositories and a copy of this repository’s worktrees); Windows user checklist: run `cargo test` and `tauri dev`, open a repository on `C:\`, then try a Debian WSL UNC path only to confirm the warning, not to prove WSL support; update [Unverified assumptions](evolgit.md#unverified-assumptions) with what was and was not verified · route: parent + user · commit: not created.

Dependencies: T1 → T2, T3, T4 → T5 → T6 → T7 → T8. T2/T3/T4 may run in parallel only while they touch disjoint module files.

Acceptance (plan row 1): list all worktrees, show the selected worktree’s changes and upstream state, and explicitly report missing Git and unavailable paths. A disposable repository with two linked worktrees must show separate states; fixtures cover detached HEAD, rename with spaces, untracked files, and no upstream. The same read-only scenarios must pass on native Windows and Linux without changing files or refs.

## Decisions
Orchestrator decisions; revisable as implementation evidence comes in.

- D1 — Use a Cargo workspace at the repository root: `crates/evolgit-git` is a pure library for parsers and the Git runner; `crates/evolgit-core` owns the environment model, repository service, typed DTOs, and errors; `src-tauri` holds the Tauri 2 app and IPC commands; `ui/` uses TypeScript, Vite, plain DOM, and the prototype’s design tokens.
- D2 — Unit-test the parsers with fixtures for unusual bytes, rename pairs, detached/locked/prunable records, and conflicts. Integration tests create disposable repositories in a temporary directory using real `git`; do not mock Git.
- D3 — The user validates Windows on their own machine by running `cargo test` and the app. Implement only `Environment::Native` here; the WSL agent is the next slice.
- D4 — Each task is one reviewable commit of about 400 authored lines, including tests and docs. Make work-unit commits on `feat/slice-1-local-worktrees` during implementation; push and PR are the user’s decision.
- D5 — Do not add a UI framework until it is needed.

## Risks
- Windows path handling and UNC paths: verify native paths; a Debian UNC path should show a warning, not be treated as WSL support.
- Non-UTF-8 filenames and locale: preserve path bytes in Git output and parse NUL-delimited records with `LC_ALL=C` rather than localised display text.
- Git versions: check capabilities and behaviour across Git 2.47 and 2.54 rather than assuming identical support.
- Large repositories: verify status stays usable within the runner’s timeout and output cap.
- `index.lock` contention: status uses `--no-optional-locks`; contention on real systems is not yet verified.
- Before application code: check native Tauri prerequisites on both platforms. Visual Studio Build Tools and WebView2 are unverified on Windows; the native Linux session has no graphical display.

## Log
- L1 — “todo ok. commitea y empieza”
- L2 — Environment facts supplied by the user and verified: Windows with Debian on WSL 2 (`wsl -l -v`: `Debian Running 2`); Git for Windows `2.54.0.windows.1`; Rust stable `rustc 1.99.1`, host `x86_64-pc-windows-msvc`; Debian Git `2.47.3`. Native Linux: Ubuntu 26.04, Git `2.53.0`, rustup stable `1.100.1`, Node 24, pnpm 11; `webkit2gtk-4.1`, `libsoup-3.0`, `gtk+-3.0`, `librsvg2-dev`, and `libayatana-appindicator3-dev` are installed; no display (session `tty`). Repositories live on Windows, inside Debian WSL, and on Linux. Visual Studio Build Tools and WebView2 on Windows are not yet verified.
