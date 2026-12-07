# EvolGit

EvolGit is a desktop Git client in development. Its first app slice will use the installed Git CLI to open local repositories and inspect their worktrees and changes on Windows and Linux without modifying them.

## Layout

- `crates/evolgit-git/`: Git CLI runner and parsers.
- `crates/evolgit-core/`: environment model, repository services, and errors.
- `src-tauri/`: Tauri 2 desktop shell and read-only IPC handlers. The placeholder page will be replaced by the planned `ui/` frontend.
- `design/`: offline desktop prototype; `tests/design/`: [prototype tests](tests/design/README.md).
- `odd/`: plans and task tracking.

## Build and test

Run these commands from the repository root.

### Linux

Install Git and stable Rust with rustup, including the `rustfmt` and `clippy` components. On Debian/Ubuntu, install the Tauri build prerequisites:

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libsoup-3.0-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev
```

```sh
. ~/.cargo/env
cargo build -p evolgit-app --offline
cargo test -p evolgit-app
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

The offline build requires the locked dependencies to be in the local Cargo cache. The app tests run Git against disposable repositories and do not open a window. Window startup (including the minimal capability) and real WebView IPC are unverified.

### Windows PowerShell — unverified

Install Git for Windows and stable Rust with the MSVC toolchain, including the `rustfmt` and `clippy` components. Install Visual Studio Build Tools with **Desktop development with C++** and the **Microsoft Edge WebView2 Runtime**.

```powershell
cargo build -p evolgit-app --offline
cargo test -p evolgit-app
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

### Placeholder icons

Real app art is pending. Run `node src-tauri/icons/generate.mjs` to regenerate the two PNGs and ICO using the default Workbench accent. The placeholder generator requires only Node.js built-ins.

## License

[MIT](LICENSE)
