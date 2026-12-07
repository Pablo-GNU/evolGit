# EvolGit

EvolGit is a desktop Git client in development. Its first app slice will use the installed Git CLI to open local repositories and inspect their worktrees and changes on Windows and Linux without modifying them.

## Layout

- `crates/evolgit-git/`: Git CLI runner and parsers.
- `crates/evolgit-core/`: environment model, repository services, and errors.
- `src-tauri/` and `ui/`: planned desktop app and frontend.
- `design/`: offline desktop prototype; `tests/design/`: [prototype tests](tests/design/README.md).
- `odd/`: plans and task tracking.

## Build and test

Run these commands from the repository root.

### Linux

Install Git and stable Rust with rustup, including the `rustfmt` and `clippy` components.

```sh
. ~/.cargo/env
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

### Windows PowerShell

Install Git for Windows and stable Rust with rustup using the MSVC toolchain and its linker. Include the `rustfmt` and `clippy` components. Tauri-specific Visual Studio Build Tools setup and WebView2 are only needed for the planned desktop app.

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

## License

[MIT](LICENSE)
