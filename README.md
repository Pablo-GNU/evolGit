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

### Placeholder icons

Real app art is pending. Run `node src-tauri/icons/generate.mjs` to regenerate the two PNGs and ICO using the default Workbench accent. The placeholder generator requires only Node.js built-ins.

## License

[MIT](LICENSE)
