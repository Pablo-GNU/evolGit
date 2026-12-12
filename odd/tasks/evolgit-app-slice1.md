# EvolGit — first implementation slice: local worktrees
Scope: open and inspect local Git worktrees on native Windows and Linux; no repository writes, hosted accounts, or WSL agent in this slice.
Resume: follow [the technical plan](evolgit.md#technical-plan) and use the read-only Workbench prototype as the UI contract. This is a tracking document; slice 1 is implemented and verified on Linux and Windows (see L8 and the [Windows checklist](#windows-checklist-for-the-user)); the open items are in T9.

## Specs
- <a id="s1"></a>S1 — Plan scope: “open an existing repository, list its worktrees, and inspect staged, unstaged, untracked, and conflicted files in the selected worktree. Prove this read-only flow on native Windows and Linux first, then run the same contract through the WSL agent. No hosted account is needed for local Git.”
- <a id="s2"></a>S2 — Git engine: “Use the installed Git CLI. Invoke it with argument arrays and an explicit repository/worktree context, never by running preview text through a shell. Parse `git worktree list --porcelain -z` and `git status --porcelain=v2 -z`, including detached/locked/prunable records, rename pairs, worktree paths, and unusual filename bytes. Report missing capabilities instead of guessing from human-readable output.”
- <a id="s3"></a>S3 — IPC boundary: “Pass typed requests to Rust; do not expose a general shell, filesystem, or network bridge.” “validate repository, ref, and path inputs again in Rust.”
- <a id="s4"></a>S4 — Read-only: “this slice never mutates a repository (no stage, commit, checkout, fetch).”
- <a id="s5"></a>S5 — Design source: “the UI of this slice follows `design/evolgit-desktop/01-workbench.html` (worktree list, changes grouped as staged/unstaged/untracked/conflicted, theme tokens) read-only subset only.”

## Tasks
- T1 · [S2](#s2), [S3](#s3) · done · Scaffold root `Cargo.toml`, `crates/evolgit-git` and `crates/evolgit-core` with empty modules and one smoke test each; add rustfmt/clippy config, `.gitignore` for `target` and `node_modules`, and a README with Linux and Windows build/test commands; `cargo test --workspace` passes · route: writer · commit: 84588cf.
- T2 · [S2](#s2) · done · Parse `git worktree list --porcelain -z`: main, linked, bare, detached, locked with reason, and prunable with reason; paths with spaces, newlines, and non-UTF-8 bytes; fixture tests (RED first) · route: writer · commit: 76f6122.
- T3 · [S2](#s2) · done · Parse `git status --porcelain=v2 -z --branch`: ordinary, renamed/copied pairs, unmerged `u` records with stage modes, untracked, ignored off, and branch headers (oid, head, upstream, ahead/behind); return typed staged, unstaged, untracked, and conflicted groups; fixture tests (RED first) · route: writer · commit: 5b30615.
- T4 · [S2](#s2), [S4](#s4) · done · Run Git using argument arrays, explicit `-C <worktree>`, `--no-optional-locks`, and a sanitised environment (`LC_ALL=C`, `GIT_TERMINAL_PROMPT=0`, no pager); enforce a timeout and output size cap; probe `git --version`, check the minimum version, and report missing Git as a typed error; integration tests against disposable repositories using real Git · route: writer · commit: 1ff93b5.
- T5 · [S1](#s1), [S2](#s2), [S4](#s4) · done · Implement the repository service in `evolgit-core`: `open_repository(path)` validates main, linked, or bare repositories, resolves the top-level where applicable and the common directory, and normalises the path; `list_worktrees` and `worktree_status(worktree path)` return typed DTOs and typed errors (not a repository, Git missing, path outside, worktree prunable or missing); integration tests with real Git, including linked worktrees and conflicts · route: writer · commit: dfa485a.
- T6 · [S3](#s3) · done · Scaffold Tauri 2 in `src-tauri` with IPC commands `open_repository`, `list_worktrees`, and `worktree_status`; use a strict capability allowlist (no shell, filesystem, or HTTP plugins), revalidate inputs in Rust, and map errors to stable codes; run `cargo test` for command handlers without a GUI · route: writer · commit: 185ea95.
- T7 · [S5](#s5) · done · Scaffold Vite and TypeScript in `ui/`; copy the prototype’s theme tokens (EvolGit default and Catppuccin variants through the same runtime); render the worktree sidebar and the selected worktree’s grouped changes and upstream state from IPC; use the prototype’s wording for empty/error states, provide keyboard navigation in both lists, and use a typed IPC client; test the view-model code with Vitest · route: writer · executed as T7a and T7b. T7a: UI scaffold, typed IPC contract with Rust/TypeScript shared JSON fixtures, dialog plugin limited to `dialog:allow-open`, build integration · commit: 4a1537e, plus the flaky-test fix c546880. T7b: view models, five themes, rendering, mock IPC build · commit: 53c1905.
- T8a · [S1](#s1), [S4](#s4) · done · Add the opt-in smoke test `crates/evolgit-core/tests/smoke_real_repository.rs`: it runs the public service API on a real repository (`EVOLGIT_SMOKE_REPO`), prints a timing line per call and ends with `READ-ONLY CHECK: OK` · route: writer · commit: be1b4aa.
- T9 · [S2](#s2), [S3](#s3) · pending · Follow-ups from L7: (1) add a headless test that invokes a registered Tauri command through the dispatcher; (2) document the minimum Git for the test that assumes the Git capability flags are true, or assert the installed capabilities; (3) run a fresh review of the T5 corrections (868def8), which were not re-reviewed; still open from the Windows verification (L8): (4) done: the folder dialog (Open…, `Ctrl+O`) opens on Windows and selecting a repository loads it (user, 2026-12-08), (5) the timings of the `\\wsl.localhost` path were not measured · route: writer + native review · commit: not created.
- T8 · [S1](#s1) · done (Linux and Windows verified, including the folder dialog on Windows; the timings of the WSL path are not measured yet and are listed in T9) · Verify the read-only flow on native Linux with real Git (disposable repositories and a copy of this repository’s worktrees); Windows user checklist: run `cargo test` and `tauri dev`, open a repository on `C:\`, then try a Debian WSL UNC path only to confirm the warning, not to prove WSL support; update [Unverified assumptions](evolgit.md#unverified-assumptions) with what was and was not verified · route: parent + user · commit: not created (docs only; see L4–L6 and the Windows checklist).

Dependencies: T1 → T2, T3, T4 → T5 → T6 → T7 → T8. T2/T3/T4 may run in parallel only while they touch disjoint module files.

Acceptance (plan row 1): list all worktrees, show the selected worktree’s changes and upstream state, and explicitly report missing Git and unavailable paths. A disposable repository with two linked worktrees must show separate states; fixtures cover detached HEAD, rename with spaces, untracked files, and no upstream. The same read-only scenarios must pass on native Windows and Linux without changing files or refs.

## Decisions
Orchestrator decisions; revisable as implementation evidence comes in.

- D1 — Use a Cargo workspace at the repository root: `crates/evolgit-git` is a pure library for parsers and the Git runner; `crates/evolgit-core` owns the environment model, repository service, typed DTOs, and errors; `src-tauri` holds the Tauri 2 app and IPC commands; `ui/` uses TypeScript, Vite, plain DOM, and the prototype’s design tokens.
- D2 — Unit-test the parsers with fixtures for unusual bytes, rename pairs, detached/locked/prunable records, and conflicts. Integration tests create disposable repositories in a temporary directory using real `git`; do not mock Git.
- D3 — The user validates Windows on their own machine by running `cargo test` and the app. Implement only `Environment::Native` here; the WSL agent is the next slice.
- D4 — Each task is one reviewable commit of about 400 authored lines, including tests and docs. Make work-unit commits on `feat/slice-1-local-worktrees` during implementation; push and PR are the user’s decision.
- D5 — Do not add a UI framework until it is needed.
- <a id="d6"></a>D6 — User decision, 2026-12-08: the Git runner follows Git’s own trust model for filters. Filter drivers the user configured (for example Git LFS) run during `status` exactly as with plain Git, because filter commands can only be defined in Git configuration and whoever can set them can already run code through hooks. The protection kept is Git’s ownership check (`safe.directory` → `dubious_ownership`). Three attempts to neutralise filters each opened new edge cases (required filters, unencodable names, submodule configs, LFS shown as modified, an unbounded walk). Inherited `GIT_CONFIG_*` variables pass through unchanged so `safe.directory` restrictions still apply.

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
- L3 — Decisions taken during execution: Tauri 2.13.0, tauri-build 2.8.0, dialog plugin 2.9.0, Vite 8.4.1, TypeScript 7.0.2, Vitest 5.1.2. The UI works with opaque repository ids and base64 `PathDto{display,raw}`. Core re-validates every worktree path against a fresh listing (`PathOutsideRepository`). Stable error codes are an IPC contract pinned by tests. The Git runner exposes only typed read-only operations, with `--no-optional-locks`, a sanitised environment, a timeout and an output cap. The UI is verified in headless Chrome through a mock IPC build (`pnpm --dir ui build:mock`) because this Linux has no display.
- L4 — Evidence: 87 Rust tests passing (2 ignored: the opt-in smoke test and a fork stress test); 97 Vitest tests; axe-core 30 runs (5 themes × 6 states) with 0 violations; the smoke test run on this repository and on a disposable repository with a linked worktree and a merge conflict, each printing `READ-ONLY CHECK: OK`. No write command is exposed to the UI.
- L5 — Problems found and fixed: the ETXTBSY flake in the fake-git tests (68 of 1,600 runs before the fix; the production runner was untouched); the UI header lacked an h1 and the WSL banner sat outside a landmark (axe); background writers stall on “Allow access outside the session worktree?” when they read or write outside the repository, so the parent pre-fetches dependency downloads and tells writers to stay inside the repository.
- L6 — UNVERIFIED: the real WebView and window (no display here); the whole Windows side (Build Tools, WebView2, `CREATE_NO_WINDOW`, drive and UNC paths, the `\\wsl.localhost` warning, Git for Windows 2.54 behaviour); the dialog plugin on Windows; performance on large repositories; `index.lock` contention with real editors.
- L7 — Native reviews, 2026-12-07/08. The whole branch exceeded the review budget, so the high-risk commits were reviewed one by one. Runner (T4): the first review found that `status` could run configured clean filters, lazily fetch objects in partial clones, and block on a killed child. Two correction rounds were rejected by the targeted validator (lineages escalated). After [D6](#d6) a fresh review found a too-broad `promisor` stderr match, then three more issues: stripping inherited config could drop a `safe.directory` restriction, the object probe could fetch on Git < 2.44, and a failed reaper start was never retried. The final runner review was APPROVED (lineage review-99632fad9b641c14) at commit 6911479. Result: lazy fetch is disabled (`GIT_NO_LAZY_FETCH`, Git ≥ 2.44); `MissingObjects` is decided by a deterministic `rev-parse`/`cat-file` probe (only on Git ≥ 2.44, never from stderr text); a polling reaper never blocks on one child and retries its start. Service (T5): the review found that a registered worktree path reused by another checkout made `status` report that checkout. The correction (efa6767, common-dir identity) was rejected because a symlink to another worktree of the same repository still passed and forward-slash `//wsl…` paths changed classification on Linux (lineage review-23e626f861e3b72e escalated). It was fixed as ordinary work in 868def8 (a worktree is present only when its own Git dir is the one registered for that exact path; `--separate-git-dir` primary checkouts are not linked; `//wsl…` is WSL only on Windows) and not re-reviewed. Tauri shell (T6): APPROVED (lineage review-7a033a46cd110a03) with two advisory follow-ups: no test invokes a registered Tauri command through the dispatcher (add a headless invoke test), and a test assumes the Git capability flags are true (document the minimum Git or assert the installed capabilities). These two advisories and the fresh review of the T5 corrections are tracked in T9. Evidence: 104 Rust tests passing (2 ignored); smoke test `READ-ONLY CHECK: OK`; branch tip 868def8 pushed to `git@github.com:Pablo-GNU/evolGit.git`.
- L8 — Windows verification by the user, 2026-12-08 (Windows with Git for Windows `2.54.0.windows.1`, Rust stable msvc, Debian on WSL 2). (1) `cargo test --workspace` on Windows: all test binaries passed (the run reached the doc-tests, which only happens when no test binary fails). (2) Opt-in smoke test against `C:\Users\user\evolGit`: `READ-ONLY CHECK: OK`. (3) Smoke test against `\\wsl.localhost\Debian\home\user\dev\sample-repo`: Git for Windows first refused with `detected dubious ownership` (the files belong to the Linux user); after the user ran `git config --global --add safe.directory '%(prefix)///wsl.localhost/Debian/home/user/dev/sample-repo'` (the form Git prints for UNC paths) the run ended `READ-ONLY CHECK: OK`. (4) The app (`cargo run -p evolgit-app` after `pnpm --dir ui build`) opened its window on Windows, so the real WebView and the IPC are verified. It opened the `C:\` repository (worktree list, branch with upstream and ahead/behind, “No changes”) and the WSL repository through `\\wsl.localhost` (WSL note banner shown, worktree and status correct). (5) Found and fixed: the dubious-ownership hint suggested a `safe.directory` value that Git does not accept for UNC paths; it now prints `'%(prefix)///host/share/...'` (commit 941a8cb). A layout bug in the note banner (label and message pushed to opposite ends) is being fixed. Not yet verified: the folder dialog on Windows, the timings of the `\\wsl.localhost` path, and `CREATE_NO_WINDOW` (no console flash) was not explicitly observed.

## Windows checklist (for the user)
Run these in PowerShell. Each step lists the expected result and the assumption it verifies. Already confirmed on this machine: rustc 1.99.1, Git 2.54.0.windows.1, Debian WSL 2 with git 2.47.3.

1. Prerequisites.
   ```powershell
   git --version
   rustc --version
   rustup show
   node --version
   pnpm --version
   & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
   (Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}').pv
   ```
   Needed: Git for Windows; Rust host `x86_64-pc-windows-msvc`; Visual Studio Build Tools with the ‘Desktop development with C++’ workload (`vswhere` prints an install path); WebView2 Runtime (the last command prints a version; present by default on Windows 11); Node 22+ and pnpm. Expected: every command prints a version or path. Verifies: Build Tools and WebView2 prerequisites (L2, L6).
2. Get the branch `feat/slice-1-local-worktrees`.
   ```powershell
   git fetch origin
   git switch feat/slice-1-local-worktrees
   git log --oneline -3
   ```
   Expected: the top commit is `be1b4aa` or a later docs commit. If the branch is not on the remote yet, pushing it is your decision. Verifies: nothing; it fixes the code under test.
3. Rust tests.
   ```powershell
   cargo test --workspace
   ```
   Expected: the build finishes and no test fails; report the totals (passed / failed / ignored). Some unix-only tests are skipped on Windows by design, so the passed total will be lower than Linux’s 87. Verifies: the runner, parsers and core on Git for Windows 2.54, `CREATE_NO_WINDOW`, and drive paths.
4. Smoke test (read-only, ignored by default).
   ```powershell
   $env:EVOLGIT_SMOKE_REPO='C:\src\repo'; cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
   $env:EVOLGIT_SMOKE_REPO='\\wsl.localhost\Debian\home\<user>\repo'; cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
   ```
   Then, inside Debian (bash, from the README):
   ```sh
   EVOLGIT_SMOKE_REPO=~/src/repo cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
   ```
   Expected: the `C:\` run ends with `READ-ONLY CHECK: OK` and fast timings. The `\\wsl.localhost` run shows the `WslUncPath` warning and slow timings (expected; this is not WSL support). The Debian run ends with `READ-ONLY CHECK: OK`. Verifies: drive and UNC path handling, the UNC warning, the timing on the slow path, and the read-only proof on real repositories.
   Note: a Debian repository read through `\\wsl.localhost` needs a `safe.directory` exception in the `%(prefix)///wsl.localhost/...` form (Git for Windows refuses it with `detected dubious ownership` otherwise). This is expected and is what slice 2 (the WSL agent) removes.
5. The app.
   ```powershell
   pnpm --dir ui install
   pnpm --dir ui build
   cargo run -p evolgit-app
   ```
   Expected: the window opens. Open a repository with Open… (folder dialog) and with the path field, then check: the worktree list; grouped changes; conflicts first; keyboard (arrows, Home/End, Enter, F5, Ctrl+O). Themes via `?theme=` are not available in the app; only the stored preference applies. Verifies: the real WebView and window, the dialog plugin (`dialog:allow-open`) on Windows, and the IPC on the real shell.
6. If something fails, copy back: the whole smoke report (from the `git:` line to the `READ-ONLY CHECK` line, or the failure message), `git --version`, `rustc --version`, the exact error text, and the Windows version (`winver` or `[System.Environment]::OSVersion`) and whether the path is native, `\\wsl.localhost`, or `/mnt/c`.
