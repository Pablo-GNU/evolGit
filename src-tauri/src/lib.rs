use std::sync::Arc;

mod commands;
pub mod ipc;

pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::new(ipc::handlers::AppState::default()))
        .invoke_handler(tauri::generate_handler![
            commands::open_repository,
            commands::list_worktrees,
            commands::worktree_status,
            commands::close_repository
        ])
        .run(tauri::generate_context!())
}
