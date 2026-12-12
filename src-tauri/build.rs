use std::{fs, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let frontend = Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend");
    println!("cargo:rerun-if-changed={}", frontend.display());
    if !frontend.try_exists()? {
        fs::create_dir(&frontend)?;
        fs::write(
            frontend.join("index.html"),
            "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>EvolGit</title><body>Build the UI to use EvolGit.</body></html>\n",
        )?;
    }

    // The Windows app bundles the static Linux agent from `resources/agent/`
    // (see the README); the directory is empty unless it was built, so that a
    // build without the agent works.
    let agent = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/agent");
    println!("cargo:rerun-if-changed={}", agent.display());
    fs::create_dir_all(&agent)?;

    let manifest = tauri_build::AppManifest::new().commands(&[
        "open_repository",
        "check_location",
        "list_worktrees",
        "worktree_status",
        "worktree_diff",
        "worktree_stage",
        "worktree_discard_preview",
        "worktree_discard",
        "close_repository",
        "recent_repositories",
        "list_environments",
        "rescan_environments",
        "enable_environment",
        "install_agent",
        "disable_environment",
        "commit_context",
        "commit_preview",
        "commit",
        "cancel_commit",
        "clone",
        "cancel_clone",
        "accept_host_key",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
