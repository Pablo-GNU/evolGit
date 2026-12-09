use std::sync::Arc;

use tauri::Manager;

mod commands;
pub mod ipc;

pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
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
