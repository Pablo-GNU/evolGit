//! `unsafe` is allowed in exactly one file of the workspace: the Windows Job
//! Object module. The workspace lint is `deny`, which also stops code that is
//! compiled out on this platform from being checked, so this test reads every
//! Rust file instead. It runs on every platform.
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use std::{fs, path::Path};

const ALLOWED: &str = "crates/evolgit-git/src/stream/windows_job.rs";
const SKIPPED_DIRS: [&str; 5] = ["target", "node_modules", ".git", "dist", "gen"];
// Built from pieces so this file does not match itself.
const LINT: &str = concat!("unsafe", "_code");
const KEYWORD: &str = concat!("unsafe", " ");
const KEYWORD_USES: [&str; 5] = ["{", "fn ", "impl", "trait ", "extern"];

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

fn rust_files(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            if !SKIPPED_DIRS.iter().any(|skipped| name == *skipped) {
                rust_files(&path, found);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// Lines that use the `unsafe` keyword (block, fn, impl, trait, extern) or
/// name the lint, outside line comments. Strings that merely contain the
/// word, such as an error message, do not count.
fn offending_lines(source: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| {
            let keyword_use = line.match_indices(KEYWORD).any(|(at, _)| {
                let before = line[..at].chars().next_back();
                let after = line[at + KEYWORD.len()..].trim_start();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '"')
                    && KEYWORD_USES.iter().any(|next| after.starts_with(next))
            });
            keyword_use || line.contains(LINT)
        })
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn only_the_windows_job_module_uses_or_allows_unsafe() {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_files(root, &mut files);
    assert!(files.len() > 20, "the walk found too few Rust files");
    let mut offenders = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if relative == ALLOWED {
            continue;
        }
        let source = fs::read_to_string(&file).unwrap();
        for line in offending_lines(&source) {
            offenders.push(format!("{relative}:{line}"));
        }
    }
    assert!(
        offenders.is_empty(),
        "unsafe outside {ALLOWED}: {offenders:?}"
    );
}

#[test]
fn the_workspace_lint_denies_unsafe_and_no_manifest_overrides_it() {
    let root = workspace_root();
    let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(workspace.contains(&format!("{LINT} = \"deny\"")));
    for member in ["crates", "src-tauri"] {
        let mut manifests = Vec::new();
        collect_manifests(&root.join(member), &mut manifests);
        for manifest in manifests {
            let text = fs::read_to_string(&manifest).unwrap();
            assert!(!text.contains(LINT), "{} sets the lint", manifest.display());
        }
    }
}

fn collect_manifests(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !SKIPPED_DIRS
                .iter()
                .any(|skipped| entry.file_name() == *skipped)
            {
                collect_manifests(&path, found);
            }
        } else if entry.file_name() == "Cargo.toml" {
            found.push(path);
        }
    }
}

#[test]
fn every_unsafe_block_in_the_windows_module_has_a_safety_comment() {
    let source = fs::read_to_string(workspace_root().join(ALLOWED)).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let blocks = offending_lines(&source)
        .into_iter()
        .filter(|&number| lines[number - 1].contains(KEYWORD));
    let mut count = 0;
    for number in blocks {
        count += 1;
        let start = number.saturating_sub(8);
        assert!(
            lines[start..number].iter().any(|l| l.contains("SAFETY:")),
            "{ALLOWED}:{number} has no SAFETY comment in the 8 lines above"
        );
    }
    assert!(
        count >= 6,
        "expected the module's unsafe blocks, found {count}"
    );
}

#[test]
fn the_detector_flags_what_it_must_and_ignores_text() {
    let u = KEYWORD;
    assert_eq!(offending_lines(&format!("let x = {u}{{ f() }};")), vec![1]);
    assert_eq!(offending_lines(&format!("pub {u}fn f() {{}}")), vec![1]);
    assert_eq!(
        offending_lines(&format!("{u}impl Send for A {{}}")),
        vec![1]
    );
    assert_eq!(offending_lines(&format!("#![allow({LINT})]")), vec![1]);
    assert!(offending_lines(&format!("// {u}{{ f() }}")).is_empty());
    assert!(offending_lines(&format!("let m = \"fatal: {u}repository\";")).is_empty());
}
