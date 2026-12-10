use std::sync::Arc;

use tauri::Manager;

mod commands;
pub mod ipc;

/// Whether the WebView keeps its own accelerator keys (print, find, reload, DevTools...). Release builds turn them off,
/// because the app is not a browser page (`ui/src/browser-keys.ts` cancels the same keys in the UI); a debug build keeps
/// them so that F12 opens DevTools. Zoom is unaffected: it follows `zoomHotkeysEnabled`, which the config leaves unset.
const fn browser_accelerator_keys() -> bool {
    cfg!(debug_assertions)
}

/// Run in the page of a debug build, so that the UI also lets the DevTools keys through (`ui/src/main.ts`): the
/// bundle is always a production build, so its own `import.meta.env.DEV` is false in `cargo run`.
const DEBUG_BUILD_SCRIPT: &str = "window.__EVOLGIT_DEBUG__ = true;";

fn main_window(
    windows: &[tauri::utils::config::WindowConfig],
) -> Option<&tauri::utils::config::WindowConfig> {
    windows.iter().find(|window| window.label == "main")
}

pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // The main window is created here (`"create": false`) to set the accelerator keys per build; any other
            // window of the config is left to Tauri.
            if let Some(config) = main_window(&app.config().app.windows) {
                let mut window = tauri::WebviewWindowBuilder::from_config(app.handle(), config)?
                    .browser_accelerator_keys(browser_accelerator_keys());
                if cfg!(debug_assertions) {
                    window = window.initialization_script(DEBUG_BUILD_SCRIPT);
                }
                window.build()?;
            }
            let mut state = ipc::handlers::AppState::default();
            // The agent that enabling a WSL distribution installs (bundle.resources).
            if let Ok(resources) = app.path().resource_dir() {
                state = state.with_agent_bundle(resources.join("agent").join("evolgit-agent"));
            }
            app.manage(Arc::new(state));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_repository,
            commands::list_worktrees,
            commands::worktree_status,
            commands::close_repository,
            commands::list_environments,
            commands::rescan_environments,
            commands::enable_environment,
            commands::install_agent,
            commands::disable_environment,
            commands::commit_context,
            commands::commit_preview,
            commands::commit,
            commands::cancel_commit
        ])
        .run(tauri::generate_context!())
}
