//! Git for Windows' selector always opens a GUI. Its `selected` value only
//! preselects a row; it does not make the selector non-interactive.
//! See git-for-windows/build-extra, `git-extra/git-credential-helper-selector.c`.

use super::{CloneError, ClonePlan, CloneRunner, GitError, OsStr, Path};
use std::process::Command;

const HELPER: &str = "credential.helper";
const SELECTOR: &str = "helper-selector";

fn config_error(code: Option<i32>) -> CloneError {
    // Config output can contain helper snippets; do not expose it on failure.
    CloneError::Git(GitError::CommandFailed {
        code,
        stderr: "Could not read Git's credential helper configuration; no clone was run".into(),
    })
}

pub(super) fn bypass_selector(
    runner: &CloneRunner,
    plan: &ClonePlan,
    destination: &Path,
    command: &mut Command,
) -> Result<(), CloneError> {
    // Use the clone's config context without discovering a repository enclosing
    // its parent or creating the destination to inspect its config.
    let git_dir = std::path::absolute(destination.join(".git"))
        .map_err(|error| CloneError::Git(error.into()))?;
    let probe = |args: &[&str]| {
        let args: Vec<_> = args.iter().map(OsStr::new).collect();
        let bytes = runner.config_probe(&plan.parent, &git_dir, &args, config_error)?;
        String::from_utf8(bytes).map_err(|_| config_error(None))
    };
    let configured = probe(&["--null", "--get-regexp", r"^credential\.(.*\.)?helper$"])?;
    let mut helpers = Vec::new();
    for entry in configured.split_terminator('\0') {
        let (key, value) = entry.split_once('\n').ok_or_else(|| config_error(None))?;
        if key == HELPER && value.is_empty() {
            helpers.clear();
        } else {
            helpers.push((key, value));
        }
    }
    let is_selector = |value: &str| value.trim().eq_ignore_ascii_case(SELECTOR);
    if !helpers.iter().any(|(_, value)| is_selector(value)) {
        return Ok(());
    }

    let selected = probe(&["--null", "--get", "credential.helperselector.selected"])?;
    let selected = selected.trim_end_matches('\0');
    let selected = match selected {
        "" | "<no helper>" => None,
        name if is_selector(name)
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':')) =>
        {
            return Err(config_error(None));
        }
        // The selector stores the helper's name, not a Git shell command.
        name => Some(format!("'{}'", name.replace('\'', "'\\''"))),
    };

    // Reset and replay in order, preserving scoped entries and resets for Git
    // itself to match (including after a redirect). Values stay out of argv.
    command.args(["-c", "credential.helper="]);
    for (index, (key, value)) in helpers
        .into_iter()
        .filter_map(|(key, value)| {
            if is_selector(value) {
                selected.as_deref().map(|name| (key, name))
            } else {
                Some((key, value))
            }
        })
        .enumerate()
    {
        let env = format!("EVOLGIT_CLONE_HELPER_{index}");
        command
            .arg(format!("--config-env={key}={env}"))
            .env(env, value);
    }
    Ok(())
}
