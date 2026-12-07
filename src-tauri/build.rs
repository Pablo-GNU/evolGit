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

    let manifest = tauri_build::AppManifest::new().commands(&[
        "open_repository",
        "list_worktrees",
        "worktree_status",
        "close_repository",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
