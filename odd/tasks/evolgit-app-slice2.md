# EvolGit — second implementation slice: WSL agent
Scope: reach Git repositories inside enabled WSL distributions through `evolgit-agent` (JSON-RPC 2.0 over stdio), with the same read-only operations as slice 1; no repository writes, hosted accounts, or listening ports in this slice.
Resume: follow [the technical plan](evolgit.md#technical-plan), row `2 · WSL`, and build on [slice 1](evolgit-app-slice1.md), which is implemented and verified on Linux and Windows. This is a tracking document; nothing is implemented yet (T1–T7 are pending). The WSL proof is only the [Windows checklist](#windows-checklist-for-the-user); Linux tests do not count as WSL proof.

## Specs
- <a id="s1"></a>S1 — Plan row `2 · WSL` (goal and proof cells): “Connect the desktop core to `evolgit-agent`, detect distro boundaries, show agent status, and warn on the slow path without blocking it. Enable distributions one by one with a confirmation (agent install, distribution started if stopped), list tool-owned distributions only on request, and rescan on demand.” Proof: “On Windows, open a WSL-native repo and a Windows repo; each selects the expected executor. Verify an unavailable distro/agent and `/mnt/c` separately. Linux and headless tests do not count as WSL proof. Verify the `wsl.exe --list --verbose` decoding with real distributions, including a stopped one (that listing does not start it is unverified) and a WSL 1 one (agent support unverified).”
- <a id="s2"></a>S2 — Architecture row `evolgit-agent` in WSL: “Run the same engine and filesystem inspection inside the selected distro over JSON-RPC on stdio. One agent connection per active distro; no listening port. Keep Git and SSH operations in the repository’s environment. Route WSL UNC locations to the corresponding distro, Windows paths to Windows Git, and warn when Linux Git is pointed at `/mnt/c`.”
- <a id="s3"></a>S3 — Architecture row Environment model: “Environments are Windows plus the WSL distributions the user has enabled (on a Linux host, just Linux). Detect distributions with `wsl.exe --list --verbose` (name, state, WSL version, default), decoding its UTF-16 output explicitly, and hide tool-owned distributions such as `docker-desktop` unless asked. A distribution is opt-in: enabling it installs `evolgit-agent` and may start the distribution, so the UI says so and asks first; disabling leaves the agent installed. The repository's location decides its environment (`\\wsl.localhost\<distro>\…` selects that distribution's agent); Settings only controls which environments EvolGit may use.”
- <a id="s4"></a>S4 — Agent delivery, user decision, 2026-12-08: “Lo lleva la app y lo instala sola (recomendado)”, with the explanation the user accepted: “La app de Windows incluye un binario de Linux estático. La primera vez lo copia a ~/.local/share/evolgit/ dentro de Debian (con tu permiso, una vez) y lo actualiza cuando cambie la versión. Tú no instalas nada.”
- <a id="s5"></a>S5 — Read-only, as in [slice 1 S4](evolgit-app-slice1.md#s4): “this slice never mutates a repository (no stage, commit, checkout, fetch).” The agent exposes only the read-only operations of slice 1 (`open_repository`, `list_worktrees`, `worktree_status`) plus the handshake; the only write it allows is the installer’s copy of the agent itself into `~/.local/share/evolgit/` (S4), done by the desktop app and not through the agent protocol.

## Tasks
- T1 · [S2](#s2), [D1](#d1) · pending · Add the workspace crate `crates/evolgit-agent` (binary) and its JSON-RPC 2.0 framing over stdin/stdout: newline-delimited JSON, one request per line, a maximum line size (value fixed here and pinned by a test), malformed JSON or an oversized line answered with a JSON-RPC error and the process kept alive, stderr for logs only, no listening port, and a clean exit when stdin reaches EOF; unit tests for the framing and the error mapping (RED first) · route: writer · commit: not created.
- T2 · [S2](#s2), [S5](#s5), [D1](#d1) · pending · Implement the agent methods over the slice 1 `RepositoryService`: `hello` (agent version, protocol version, Git capabilities in the shape of `GitDto`), `open_repository`, `list_worktrees` and `worktree_status`, with the same DTO shapes as the IPC fixtures in `src-tauri/tests/fixtures/ipc` (paths as base64 raw bytes, slice 1 stable error codes carried unchanged). The DTOs live today in `src-tauri/src/ipc/dto.rs` and the agent must not depend on the Tauri crate, so this task decides where the shared wire types live (for example `evolgit-core`) and keeps the fixtures as the contract for both. Test end-to-end on Linux by spawning the agent binary with pipes against disposable repositories (linked worktree, conflict, non-UTF-8 name, EOF exit); this is NOT WSL proof · route: writer · commit: not created.
- T3 · [S1](#s1), [S3](#s3), [D4](#d4) · pending · Add the `wsl.exe --list --verbose` parser and the routing: decode UTF-16LE with or without BOM and, when `WSL_UTF8=1` is honoured, UTF-8, detecting the encoding by content; parse name, state (Running/Stopped), WSL version (1/2) and the default marker `*`, including names with spaces; hide tool-owned distributions such as `docker-desktop` unless asked. Extend location routing so `\\wsl$\<distro>\…` and `\\wsl.localhost\<distro>\…` map to `Environment::Wsl { distro }` with the Linux path `/…`, drive paths stay Native, and `/mnt/<drive>/…` keeps the `SlowWindowsMount` warning; add `Environment::Wsl { distro }` to the `#[non_exhaustive]` enum in `crates/evolgit-core/src/environment.rs`. Fixture tests for both encodings (RED first) and for the routing table. Independent of T1/T2 · route: writer · commit: not created.
- T4 · [S2](#s2), [S3](#s3), [D2](#d2) · pending · Add the Windows-side agent client in `evolgit-core`: spawn through `wsl.exe --distribution <name> --exec <absolute agent path> --stdio`, handshake (`hello` and protocol version check), request/response with timeouts, restart with backoff when the process dies, one long-lived process per enabled distribution, and typed errors `wsl_unavailable`, `distro_not_found`, `agent_not_installed`, `agent_failed` and `protocol_mismatch`, added as NEW stable IPC error codes and pinned in `src-tauri/tests/fixtures/ipc/errors.json`. Make `RepositoryService` use the client for `Environment::Wsl`. Test on Linux with a fake `wsl` executable that execs the real agent or fails on demand (stopped distro, missing agent, mismatch, crash) · route: writer · commit: not created.
- T5 · [S4](#s4), [D3](#d3) · pending · Build, bundle and install the agent: target `x86_64-unknown-linux-musl` with Rust’s self-contained musl linking, shipped in the Windows app resources; installer with the user’s one-time confirmation: write to `~/.local/share/evolgit/agent/<version>/evolgit-agent` through `wsl.exe --exec` reading the binary from stdin into a temporary file, `sha256sum` verification, `chmod 0755`, atomic rename; remove older versions only after a successful handshake. Tests with a fake `wsl` (checksum mismatch, interrupted copy leaves no partial binary, second run is a no-op, cleanup keeps the running version). Document the build for Windows; cross-building the musl target from Windows is UNVERIFIED, and plan B builds the agent inside the distribution or in CI · route: writer · commit: not created.
- T6 · [S1](#s1), [S3](#s3), [D5](#d5), [D6](#d6), [D7](#d7) · pending · IPC and UI: commands `list_environments` and `enable_environment` (explicit confirmation listing what will happen: start the distribution if stopped, install the agent), disabling an environment, rescan on demand, tool-owned distributions listed only on request; route opened paths through T3 (an `environment` field is added to `RepositoryDto` and the IPC fixtures); show an environment indicator per repository (Windows / WSL · Debian) and an agent status (starting, ready, failed with reason, install needed) with the five themes and the slice 1 accessibility bar (axe 0 violations); no new UI framework; mock scenarios for the headless Chrome build (`pnpm --dir ui build:mock`); Vitest for the new view models; handler tests without a GUI · route: writer · commit: not created.
- T7 · [S1](#s1), [S5](#s5) · pending · Verify: Linux automated tests (`cargo test --workspace`, `pnpm --dir ui test`, mock-build axe run); the user’s Windows checklist below (enable Debian, open `/home/user/dev/sample-repo` through the agent with NO `safe.directory` exception needed, compare timings with the `\\wsl.localhost` path, stopped distribution, agent missing or corrupted, a `/mnt/c` repository from inside Debian); update [Unverified assumptions](evolgit.md#unverified-assumptions) with what was and was not verified · route: parent + user · commit: not created.

Dependencies: T1 → T2; T3 independent; T2 + T3 → T4 → T5 → T6 → T7.

Acceptance (plan row 2): on Windows, a WSL-native repository opened by its Linux path or its `\\wsl.localhost` path is served by the Debian agent, and a Windows repository is served by Windows Git; each shows the expected environment and returns the same read-only results as slice 1. An unavailable distribution, a missing or corrupted agent, a protocol mismatch and a `/mnt/c` repository each end in an explicit status or warning, never a hang or a silent fallback. Linux and headless tests do not count as WSL proof.

## Decisions
Orchestrator decisions; revisable as implementation evidence comes in.

- <a id="d1"></a>D1 — New workspace crate `crates/evolgit-agent` (binary) that links `evolgit-core`/`evolgit-git` and serves JSON-RPC 2.0 over stdin/stdout with newline-delimited JSON (one request per line). Methods mirror slice 1: `hello` → agent version + protocol version + Git capabilities; `open_repository`, `list_worktrees`, `worktree_status` with the same DTO shapes as the IPC fixtures, paths as base64 raw bytes. stderr is for logs only; the agent never listens on a port and exits when stdin closes.
- <a id="d2"></a>D2 — Transport on Windows: `wsl.exe --distribution <name> --exec <absolute agent path> --stdio`. Use `--exec` so no shell interprets anything; never `bash -c`. One long-lived agent process per enabled distribution, restarted on crash with backoff. Protocol version handshake; a mismatch triggers a reinstall.
- <a id="d3"></a>D3 — Bundled static binary: target `x86_64-unknown-linux-musl` built with Rust’s self-contained musl linking, shipped inside the Windows app resources. Installed, with the user’s one-time confirmation, to `~/.local/share/evolgit/agent/<version>/evolgit-agent` inside the distribution: copy through `wsl.exe --exec` reading from stdin into a temporary file, then atomic rename, `chmod 0755`, checksum verified with `sha256sum`; older versions are removed after a successful handshake.
- <a id="d4"></a>D4 — Environment model: `Environment::Native` plus `Environment::Wsl { distro }` (the enum is already `#[non_exhaustive]`). Distribution discovery with `wsl.exe --list --verbose` decoded as UTF-16LE (with or without BOM) and, when `WSL_UTF8=1` is honoured, UTF-8: detect by content and unit-test both. Routing: `\\wsl$\<distro>\…` and `\\wsl.localhost\<distro>\…` map to `Wsl { distro }` with the Linux path `/…`; Windows drive paths stay Native; `/mnt/<drive>/…` inside a distro keeps the existing slow-mount warning.
- <a id="d5"></a>D5 — Enabling a distribution is explicit: a confirmation dialog in the UI lists what will happen (start the distribution if stopped, install the agent). Only enabled distributions are used; the user can disable one.
- <a id="d6"></a>D6 — On Linux hosts there is no WSL: everything stays Native.
- <a id="d7"></a>D7 — No new UI framework. The UI gains an environment indicator per repository (Windows / WSL · Debian) and an agent status (starting, ready, failed with reason, install needed), keeping the five themes and the accessibility bar of slice 1 (axe 0 violations).
- <a id="d8"></a>D8 — Settled open questions (orchestrator, 2026-12-08): (1) `close_repository` is also an agent method, so the agent can drop its repository handle; (2) a `\\wsl$\<distro>\…` or `\\wsl.localhost\<distro>\…` path whose distribution is not enabled keeps the slice 1 behaviour (Windows Git over the UNC path with the `WslUncPath` note) and the note offers an explicit “Enable <distro>” action; nothing is enabled silently; (3) once a path is served by the agent the `WslUncPath` note is not shown, because the slow path is no longer used; the environment indicator shows `WSL · <distro>` instead. Work happens on branch `feat/slice-2-wsl-agent`, created from `feat/slice-1-local-worktrees` because slice 1 is not merged into `main` yet.

## Risks
- Encoding of `wsl.exe` output: it is UTF-16LE by default and `WSL_UTF8=1` changes it; the detection by content is only proven against fixtures until the user supplies real bytes (checklist step 4).
- Whether `wsl.exe --list --verbose` starts a stopped distribution is unverified (checklist step 4); the UI must not promise either behaviour before that.
- WSL 1 support is unverified: the agent may not run, or may behave differently on the Windows-backed filesystem. The user’s machine has only a WSL 2 distribution, so this stays open unless a WSL 1 distribution is created.
- Cross-building `x86_64-unknown-linux-musl` from Windows is UNVERIFIED; plan B builds the agent inside the distribution or in CI.
- Antivirus or SmartScreen may flag or quarantine a Linux binary shipped inside the Windows app resources.
- First-start latency of a stopped distribution may exceed the client timeouts; the timeout values and the “starting” status must be validated on the real machine.
- File permissions and ownership in the user’s home: `~/.local/share/evolgit/` may not exist, may be read-only, or may sit on a filesystem without the executable bit.
- The same Git repository path may exist in several enabled distributions; the environment must be part of the repository identity.
- Agent upgrades while the app runs: a running older agent must keep working until the new one has completed the handshake, and removal of old versions must never delete the running binary.
- Shared DTOs: moving the wire types out of `src-tauri` must not change the slice 1 IPC fixtures, which remain the contract.
- Open questions about `close_repository`, not-enabled distributions and the `WslUncPath` note are settled in [D8](#d8).

## Log
- L1 — Slice 1 outcome that motivates this slice ([slice 1 L8](evolgit-app-slice1.md)): reading a Debian repository through `\\wsl.localhost` needed a `safe.directory` exception in the `%(prefix)///wsl.localhost/...` form, used Windows Git on Linux files, and the WSL note banner promised WSL support later.
- L2 — Environment facts supplied by the user and verified in slice 1: Windows; Git for Windows `2.54.0.windows.1`; Rust stable `rustc 1.99.1`, host `x86_64-pc-windows-msvc`; Debian on WSL 2 running; Debian Git `2.47.3`; Debian user `user`; repositories in `/home/user/dev` (for example `sample-repo`). Native Linux dev machine: Ubuntu 26.04, Git `2.53.0`, rustup stable `1.100.1`, Node 24, pnpm 11; `webkit2gtk-4.1`, `libsoup-3.0`, `gtk+-3.0`, `librsvg2-dev` and `libayatana-appindicator3-dev` are installed; no display (session `tty`).
- L3 — Progress and evidence, 2026-12-08. T1 (agent crate, JSON-RPC over stdio, static musl build) 061b00b; T3 (`wsl.exe` decoding and parsing, `Environment::Wsl`, `route_location`) 99dd88b; T2 (shared `evolgit-wire` crate used by the Tauri shell and the agent, agent methods `open_repository`/`list_worktrees`/`worktree_status`/`close_repository`, end-to-end test against real Git; Linux proof only) 72049e4; 182 Rust tests passing. Native review of T1+T3 (lineage review-6161424f42e235ce) found that `hello` ignored arguments and that the `wsl.exe` parser truncated names with spaces and multi-word states; fixed in d5c9c93 (`hello` answers `-32602`, column-based parsing); the targeted validator confirmed the fixes but escalated because column parsing accepts fewer hypothetical layouts (attached `*` marker, multi-word header labels, three-word diagnostics). Disposition: settled against real output instead of guesses. The user captured `wsl.exe --list --verbose` on Windows (Spanish locale): 136 bytes, UTF-16LE without BOM, CRLF, header printed in English (`  NAME      STATE           VERSION`), row `* Debian    Running         2`, and the same with `Stopped`; both decode and parse correctly and are pinned as tests. Whether listing starts a stopped distribution is still undecided: the captured listing showed `Stopped`, but a later `wsl -l -v` showed `Running`, so a clean re-test (terminate, list, wait, list, with nothing else touching WSL) is needed.

## Windows checklist (for the user)
Run these in PowerShell. Each step lists the expected result and the assumption it verifies. Steps marked **[needs T…]** depend on tasks that do not exist yet; skip them until that task is done. Already confirmed on this machine (slice 1): rustc 1.99.1, Git 2.54.0.windows.1, Debian WSL 2 with git 2.47.3. In Debian commands, `--exec` does not expand `~`, so absolute paths are used.

1. Prerequisites.
   ```powershell
   wsl -l -v
   wsl --status
   wsl -d Debian --exec git --version
   wsl -d Debian --exec uname -m
   git --version
   rustc --version
   rustup show
   node --version
   pnpm --version
   ```
   Expected: `wsl -l -v` lists `Debian` with version `2` (note its state); `uname -m` prints `x86_64`; the other commands print versions. Verifies: the distribution name and architecture the agent binary must match (D3), and the slice 1 toolchain.
2. Get the slice 2 branch.
   ```powershell
   git fetch origin
   git switch feat/slice-2-wsl-agent
   git log --oneline -3
   ```
   Expected: the top commit is the one the parent names when asking for this run (the branch name is not decided yet). Verifies: nothing; it fixes the code under test.
3. Rust tests. **[needs T1–T5 for the agent and client tests]**
   ```powershell
   cargo test --workspace
   ```
   Expected: the build finishes and no test fails; report the totals (passed / failed / ignored). Tests that use a fake `wsl` executable or run the agent through Unix pipes are Unix-only and are skipped on Windows by design. The `wsl.exe` parser and routing tests (T3) must run and pass on Windows. Verifies: the parser and routing on the real Windows target and that the new crates build with the MSVC toolchain.
4. Capture the real `wsl.exe --list --verbose` bytes, and check what listing does to a stopped distribution. Does not depend on later tasks.
   ```powershell
   wsl --terminate Debian
   wsl -l -v
   wsl.exe --list --verbose | Out-File "$env:TEMP\wsl-list-default.txt"
   cmd /c "wsl.exe --list --verbose > %TEMP%\wsl-list-raw.bin"
   Format-Hex -Path "$env:TEMP\wsl-list-raw.bin" | Select-Object -First 4
   $env:WSL_UTF8 = '1'
   cmd /c "wsl.exe --list --verbose > %TEMP%\wsl-list-utf8.bin"
   Format-Hex -Path "$env:TEMP\wsl-list-utf8.bin" | Select-Object -First 4
   Remove-Item Env:\WSL_UTF8
   wsl -l -v
   ```
   Expected: the first listing after `--terminate` shows Debian `Stopped`, and the last listing still shows `Stopped` (if it shows `Running`, listing starts a distribution; report it). The raw file has a `FF FE` BOM or bytes alternating with `00` (UTF-16LE); the `WSL_UTF8` file is plain ASCII/UTF-8 if the variable is honoured. Copy the hex lines back; they become fixtures for T3. Verifies: UTF-16 decoding and `WSL_UTF8` behaviour (L2 and plan row 2 proof), and the unverified claim that listing does not start a stopped distribution.
5. Baseline of the slice 1 path, then remove the earlier `safe.directory` exception so the agent has to work without it.
   ```powershell
   $env:EVOLGIT_SMOKE_REPO='\\wsl.localhost\Debian\home\user\dev\sample-repo'; cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
   git config --global --get-all safe.directory
   git config --global --fixed-value --unset-all safe.directory '%(prefix)///wsl.localhost/Debian/home/user/dev/sample-repo'
   git config --global --get-all safe.directory
   git -C '\\wsl.localhost\Debian\home\user\dev\sample-repo' status --short
   ```
   Expected: the first run ends with `READ-ONLY CHECK: OK` and prints the slice 1 timings (keep them for step 10); the second `--get-all` no longer lists the `%(prefix)///wsl.localhost/...` entry; the final `git status` fails with `detected dubious ownership` (this proves the exception was what made slice 1 work). The `--fixed-value` flag is used because the plain `--unset-all <name> <value>` form treats the value as a regular expression, where the parentheses in `%(prefix)` would not match literally; if `--fixed-value` is rejected, remove the line with `git config --global --edit`. Do not re-add the exception for the rest of the run. Verifies: the baseline timings of the `\\wsl.localhost` path (open item T9.5 of slice 1) and that the agent, not a Git setting, is what makes the repository readable.
6. Build the agent. **[needs T5; the exact commands are fixed by T5]**
   ```powershell
   rustup target add x86_64-unknown-linux-musl
   cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl
   ```
   Expected: the build finishes and produces a static `evolgit-agent`. If it fails on Windows (cross-linking is UNVERIFIED), use plan B inside Debian (needs Rust in Debian) and report which was used:
   ```powershell
   wsl -d Debian --exec sh -c "cd /home/user/dev/evolGit && cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl"
   ```
   Also note whether Windows Defender or SmartScreen flags or quarantines the binary or the app that bundles it. Verifies: the musl build path and the antivirus risk.
7. Talk to the agent directly. **[needs T2 and T5; replace `<version>` with the installed version directory]**
   ```powershell
   '{"jsonrpc":"2.0","id":1,"method":"hello"}' | wsl -d Debian --exec /home/user/.local/share/evolgit/agent/<version>/evolgit-agent --stdio
   ```
   Expected: one JSON line with the agent version, protocol version and Git capabilities, then the process exits because stdin closed. Verifies: the stdio JSON-RPC contract and the exit on EOF through the real `wsl.exe` (stdin pipe, line endings and encoding from PowerShell). Run it after step 9 installs the agent, or install by hand if the installer is not ready.
8. Run the app. **[needs T6]**
   ```powershell
   pnpm --dir ui install
   pnpm --dir ui build
   cargo run -p evolgit-app
   ```
   Expected: the window opens; the environment list shows Windows and Debian (Debian not enabled yet); `docker-desktop` or other tool-owned distributions are hidden unless requested; rescan updates the list. Verifies: the packaged app and `list_environments` on the real shell.
9. Enable Debian. **[needs T5 and T6]**
   ```powershell
   wsl -l -v
   wsl -d Debian --exec ls -l /home/user/.local/share/evolgit/agent
   wsl -d Debian --exec sha256sum /home/user/.local/share/evolgit/agent/<version>/evolgit-agent
   ```
   In the app, enable Debian and read the confirmation dialog before accepting. Expected: the dialog says it will start the distribution if stopped and install the agent; after accepting, the status goes starting → ready; the directory contains only `<version>` with `evolgit-agent` mode `-rwxr-xr-x`, and the checksum equals the one of the bundled binary. Decline once first: nothing may be installed and no agent process may start. Verifies: explicit opt-in (D5), the installation location, checksum and permissions (D3), and S4.
10. Open the WSL repository through the agent. **[needs T6]** In the app, open `/home/user/dev/sample-repo`, then open `\\wsl.localhost\Debian\home\user\dev\sample-repo`. Compare with Debian itself:
    ```powershell
    wsl -d Debian --exec git -C /home/user/dev/sample-repo status --porcelain=v2 --branch
    wsl -d Debian --exec git -C /home/user/dev/sample-repo worktree list
    $env:EVOLGIT_SMOKE_REPO='\\wsl.localhost\Debian\home\user\dev\sample-repo'; Measure-Command { cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture } | Select-Object TotalSeconds
    ```
    Expected: both paths open with no `safe.directory` exception and no `dubious ownership` error, show the environment indicator `WSL · Debian` and agent status `ready`, and list the same worktrees and the same changes as Debian’s own Git. The UI response (refresh with `F5`) is noticeably faster than the slice 1 timings from step 5; report both numbers. Report whether the `WslUncPath` warning banner still appears for the `\\wsl.localhost` path when it is served by the agent (open question in Risks). Verifies: routing of both path forms to the agent (D4), the removal of the ownership problem, and the timings.
11. Windows repository stays native. **[needs T6]** Open `C:\Users\user\evolGit`. Expected: indicator `Windows`, no agent involved, same result as slice 1. Verifies: “each selects the expected executor”.
12. `/mnt/c` repository from inside Debian. **[needs T6]** With Debian enabled, open `/mnt/c/Users/user/evolGit`. Expected: it is served by the Debian agent (indicator `WSL · Debian`) with the `SlowWindowsMount` warning, it works but slowly, and the warning does not block it. Verifies: the `/mnt/c` case (S2) separately from the other cases.
13. Stopped distribution. **[needs T6]**
    ```powershell
    wsl --terminate Debian
    wsl -l -v
    ```
    Expected: Debian is `Stopped`. Press `F5` in the app, or open `/home/user/dev/sample-repo` again: the agent status shows starting then ready (or a failed reason, never a hang), the repository loads, and `wsl -l -v` shows `Running` afterwards. Note the time to ready. With the app running, repeat `wsl --terminate Debian` and watch the agent restart with backoff and the status change. Verifies: the stopped-distribution path, first-start latency, and restart on crash.
14. Agent missing and corrupted. **[needs T4 and T6]** Only the app’s own directory is touched.
    ```powershell
    wsl -d Debian --exec rm -r /home/user/.local/share/evolgit/agent
    ```
    Reopen the repository. Expected: status `install needed` (code `agent_not_installed`), nothing is reinstalled without a new confirmation, and accepting reinstalls and returns to `ready`. Then corrupt it:
    ```powershell
    wsl -d Debian --exec truncate -s 0 /home/user/.local/share/evolgit/agent/<version>/evolgit-agent
    ```
    Reopen. Expected: a failed or install-needed status with a reason (`agent_failed` or a checksum mismatch), not a crash or a hang, and a reinstall after confirmation restores `ready`. Verifies: the unavailable-agent proof of plan row 2 and the installer’s checksum.
15. Disable Debian. **[needs T6]** Disable Debian in the app, then open `/home/user/dev/sample-repo` and its `\\wsl.localhost` path. Expected: no agent process is started (`wsl -d Debian --exec pgrep -a evolgit-agent` prints nothing), the agent file stays installed, and the app behaves as decided for the open question in Risks. Verifies: opt-in and disable (D5, S3).
16. If something fails, copy back: the exact error text and the status shown in the UI, the output of `wsl -l -v` and `wsl --status`, `git --version` and `rustc --version`, the hex output of step 4, the stderr of the agent (run `wsl -d Debian --exec /home/user/.local/share/evolgit/agent/<version>/evolgit-agent --stdio` by hand and paste what it prints), the Windows version (`winver` or `[System.Environment]::OSVersion`), and whether the path is native, `\\wsl.localhost`, a Linux path, or `/mnt/c`. A WSL 1 distribution is not available on this machine, so WSL 1 stays unverified unless one is created with `wsl --set-version <name> 1`.
