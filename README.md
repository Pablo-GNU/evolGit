# EvolGit

EvolGit is a desktop Git client in development. Its first app slice will use the installed Git CLI to open local repositories and inspect their worktrees and changes on Windows and Linux without modifying them.

## Layout

- `crates/evolgit-git/`: Git CLI runner and parsers.
- `crates/evolgit-core/`: environment model, repository services, and errors.
- `src-tauri/`: Tauri 2 desktop shell and read-only IPC handlers.
- `ui/`: Vite/TypeScript frontend and typed IPC client.
- `design/`: offline desktop prototype; `tests/design/`: [prototype tests](tests/design/README.md).
- `odd/`: plans and task tracking.

## Build and test

Run these commands from the repository root. For the frontend, install Node.js 24 and pnpm 11.

Build the UI before the app to embed it in the desktop binary. Without a UI build, Cargo creates a stub page when `src-tauri/frontend/` is absent, so Rust builds and tests do not require Node. Offline installs/builds require the locked dependencies to be in the local caches.

### Linux

Install Git and stable Rust with rustup, including the `rustfmt` and `clippy` components. On Debian/Ubuntu, install the Tauri build prerequisites:

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libsoup-3.0-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev
```

```sh
pnpm --dir ui install --offline
pnpm --dir ui build
pnpm --dir ui test
pnpm --dir ui typecheck
pnpm --dir ui build:mock

. ~/.cargo/env
cargo build -p evolgit-app --offline
cargo test -p evolgit-app --offline
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo fmt --all --check
```

The app tests run Git against disposable repositories and do not open a window. Window startup and real WebView IPC are unverified, as is the folder picker on Windows.

### UI mock mode

`pnpm --dir ui build:mock` writes a mock-data bundle to `ui/dist-mock/` (gitignored) that opens straight from `file://` in a browser, with no Tauri and no Git. `pnpm --dir ui dev:mock` serves the same mock data with Vite. The path typed into the path field selects the scenario: `/demo/main` (linked, detached, locked, prunable/missing, bare and non-UTF-8 worktrees), `/demo/clean`, `/demo/conflict`, `/demo/many` (10,000 untracked files), `/demo/wsl`, and `/demo/errors/<code>` for each stable error code (for example `/demo/errors/git_missing`). Add `?theme=latte` (or `frappe`, `macchiato`, `mocha`) to the URL to switch theme. The production bundle contains none of this mock code.

### Windows PowerShell — unverified

Install Git for Windows and stable Rust with the MSVC toolchain, including the `rustfmt` and `clippy` components. Install Visual Studio Build Tools with **Desktop development with C++** and the **Microsoft Edge WebView2 Runtime**.

```powershell
pnpm --dir ui install --offline
pnpm --dir ui build
pnpm --dir ui test
pnpm --dir ui typecheck
pnpm --dir ui build:mock

cargo build -p evolgit-app --offline
cargo test -p evolgit-app --offline
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo fmt --all --check
```

### Build the WSL agent

The Windows app ships `evolgit-agent` as a static Linux binary (target `x86_64-unknown-linux-musl`, Rust's self-contained musl linking) and installs it, once the user confirms, into `~/.local/share/evolgit/agent/<version>/evolgit-agent` inside the WSL distribution. `<version>` is the workspace version in the root `Cargo.toml` (`cargo pkgid -p evolgit-agent` prints it after `#`). `.cargo/config.toml` sets the linker (`rust-lld`, which ships with the toolchain, so no Linux C compiler is needed) and `-C link-self-contained=yes` for that target.

The app bundles whatever is in `src-tauri/resources/agent/` (gitignored) as `agent/evolgit-agent` in its resource directory (`bundle.resources` in `src-tauri/tauri.conf.json`). The folder is created empty by `src-tauri/build.rs`, so a build without the agent, such as the Linux development build, works. Build the agent before the app when you want to bundle it; the installer API is `evolgit_agent_client::Installer`.

Linux (verified with Rust 1.100.1 on Ubuntu 26.04; `ldd` prints `statically linked`):

```sh
rustup target add x86_64-unknown-linux-musl
cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl --offline
mkdir -p src-tauri/resources/agent
cp target/x86_64-unknown-linux-musl/release/evolgit-agent src-tauri/resources/agent/evolgit-agent
file src-tauri/resources/agent/evolgit-agent
ldd src-tauri/resources/agent/evolgit-agent
```

Windows PowerShell — **UNVERIFIED**: cross-building the musl target from Windows has not been tried. The workspace is pure Rust and the same configuration links on Linux with `rust-lld` alone, but nobody has run it on Windows.

```powershell
rustup target add x86_64-unknown-linux-musl
cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl
New-Item -ItemType Directory -Force src-tauri\resources\agent | Out-Null
Copy-Item target\x86_64-unknown-linux-musl\release\evolgit-agent src-tauri\resources\agent\evolgit-agent
```

Plan B if that fails (also UNVERIFIED as written): build the same command inside the distribution (it needs Rust, a C compiler and a clone of this repository there) or in CI, then copy the file to `src-tauri/resources/agent/evolgit-agent`. The clone path is an example; adapt it. `wsl --exec` does not read your shell profile, so the commands use the absolute `~/.cargo/bin/` paths (written out, because `~` is not expanded either):

```powershell
# Once, inside Debian. Rust through rustup (its proxies live in ~/.cargo/bin, which a
# non-login `wsl --exec` does not have on PATH, hence the absolute paths), and a C
# compiler, which the host-side build scripts and proc-macros need:
wsl -d Debian -u root --exec apt-get update
wsl -d Debian -u root --exec apt-get install -y build-essential git
wsl -d Debian --exec /home/user/.cargo/bin/rustup target add x86_64-unknown-linux-musl
# A clone inside Debian's own filesystem. /home/user/dev/evolGit is an example: use your
# own path everywhere below, or create it with (replace <repository URL>):
wsl -d Debian --exec git clone <repository URL> /home/user/dev/evolGit
wsl -d Debian --exec git -C /home/user/dev/evolGit switch feat/slice-2-wsl-agent
# The build (same command as above, with Debian's cargo):
wsl -d Debian --cd /home/user/dev/evolGit --exec /home/user/.cargo/bin/cargo build -p evolgit-agent --release --target x86_64-unknown-linux-musl
Copy-Item '\\wsl.localhost\Debian\home\user\dev\evolGit\target\x86_64-unknown-linux-musl\release\evolgit-agent' src-tauri\resources\agent\evolgit-agent
```

After either Windows copy, refresh the bundled file's timestamp before running the app. `Copy-Item` can preserve `LastWriteTime`, so `cargo run` may reuse a stale resource under `target/debug`:

```powershell
(Get-Item src-tauri\resources\agent\evolgit-agent).LastWriteTime = Get-Date
```

The installer runs only `wsl.exe --distribution <name> --exec <program> <args>` (no shell, nothing interpolated), each command with a deadline (30 s, 60 s for the first one, which may boot a stopped distribution; a hung command is killed and the install fails with `agent_failed` naming the step). The order is: `printenv HOME`; containment checks around `mkdir -p` (`realpath` with one operand on the deepest existing prefix of the version directory before anything is created, then on the full path after it, each result must sit where it belongs under the resolved home); an agent already installed is reused only as a regular, executable, non-link file (`test -f`, `test ! -L`, `test -x`) whose `sha256sum` equals the SHA-256 computed from the bundled file, and then nothing is copied, but the containment checks, a no-op `mkdir -p`, a handshake with the installed agent and the marker check (the marker is rewritten only if it differs) still run; otherwise `mktemp` in the same directory, `dd` from stdin, `sha256sum` against that checksum (a missing `sha256sum` or empty output is its own error), `chmod 0755`, `sync`, a handshake with the staged file (expected protocol and agent version, within the request deadline), and only then `mv -fT` onto the final path (GNU `mv`: a directory at that path makes it fail, a symlink there is replaced, never followed). A failed step removes the temporary file and leaves an existing agent in place. Then the `.evolgit-installed` marker records the agent's SHA-256 (bookkeeping for `Installer::prune`; a failure writing it does not fail the install). Install never removes other versions, so concurrent app instances cannot delete each other's agent; old versions stay on disk (about 1.2 MB each). `Installer::prune(running)` exists, deletes only directories the installer owns (the marker matches the binary and nothing else is inside) and never `rm -rf`, but nothing calls it yet: coordinated pruning across app instances is a follow-up (decision D10 in `odd/tasks/evolgit-app-slice2.md`). Linux tests with a fake `wsl` pass; real `wsl.exe` behaviour (including `printenv HOME` under `--exec` and binary stdin through `wsl.exe`) is unverified and is part of the Windows checklist in `odd/tasks/evolgit-app-slice2.md`.

### Try it on a real repository

An opt-in smoke test inspects any repository through the public service API (open, list worktrees, status of every existing worktree) and prints a compact report with a timing line per call, which shows the slow path on `\\wsl$` or `/mnt/c` locations. It is ignored by default.

Linux/WSL bash:

```sh
EVOLGIT_SMOKE_REPO=~/src/repo cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
```

Windows PowerShell:

```powershell
$env:EVOLGIT_SMOKE_REPO='C:\src\repo'; cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
```

The test is read-only: it snapshots HEAD, refs, the worktree list, each worktree's status and index size/mtime with plain `git` before and after, and ends with `READ-ONLY CHECK: OK` or fails with the diff. If an editor saved files during the run, the diff can be legitimate; rerun it. When reporting a problem, copy back the whole printed report (from the `git:` line to the `READ-ONLY CHECK` line, or the failure message), the OS, and whether the path is native, `\\wsl$`, or `/mnt/c`.

### Placeholder icons

Real app art is pending. Run `node src-tauri/icons/generate.mjs` to regenerate the two PNGs and ICO using the default Workbench accent. The placeholder generator requires only Node.js built-ins.

## License

[MIT](LICENSE)
