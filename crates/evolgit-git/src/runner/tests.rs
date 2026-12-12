use super::*;
use std::env;

#[test]
fn parses_release_and_vendor_versions() {
    for (raw, expected) in [
        ("git version 2.54.0.windows.1", (2, 54, 0)),
        ("git version 2.53.0", (2, 53, 0)),
        ("git version 2.47.3", (2, 47, 3)),
        ("git version 2.39.5 (Apple Git-154)", (2, 39, 5)),
    ] {
        let version = parse_version(format!("{raw}\r\n").as_bytes()).unwrap();
        assert_eq!((version.major, version.minor, version.patch), expected);
        assert_eq!(version.raw, raw);
    }
}

#[test]
fn rejects_empty_or_unparsable_versions() {
    for raw in ["", "garbage", "git version 2.53", "git version 2.53.bad"] {
        assert_eq!(
            parse_version(raw.as_bytes()),
            Err(GitError::UnparsableVersion { raw: raw.into() })
        );
    }
}

#[test]
fn command_uses_an_argument_array() {
    let dir = "repo with spaces";
    let command = GitRunner::new().command(Path::new(dir), &["status", "--porcelain=v2"]);
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "-c",
            "core.quotePath=false",
            "-c",
            "color.ui=false",
            "-c",
            "core.fsmonitor=false",
            "--no-pager",
            "-C",
            dir,
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
        ]
    );
}

#[test]
fn command_sanitises_environment_without_clearing_it() {
    use std::{collections::BTreeMap, ffi::OsStr};

    let command = GitRunner::new().command(Path::new("."), &["--version"]);
    let env: BTreeMap<_, _> = command.get_envs().collect();
    for removed in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_NAMESPACE",
        "GIT_PAGER",
    ] {
        assert_eq!(env.get(OsStr::new(removed)), Some(&None), "{removed}");
    }
    for (name, value) in [
        ("LC_ALL", "C"),
        ("LANG", "C"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_LAZY_FETCH", "1"),
    ] {
        assert_eq!(env.get(OsStr::new(name)), Some(&Some(OsStr::new(value))));
    }
    for inherited in [
        "HOME",
        "USERPROFILE",
        "PATH",
        "GIT_CEILING_DIRECTORIES",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
    ] {
        assert!(!env.contains_key(OsStr::new(inherited)), "{inherited}");
    }
}

#[test]
fn command_keeps_inherited_config_variables_like_plain_git() {
    let names = ["GIT_CONFIG_COUNT", "GIT_CONFIG_KEY_0", "GIT_CONFIG_VALUE_0"];
    for name in names {
        env::set_var(name, "1");
    }
    let command = GitRunner::new().command(Path::new("."), &[]);
    for name in names {
        env::remove_var(name);
        assert!(command.get_envs().all(|(key, _)| key != name), "{name}");
    }
}

#[test]
fn sweep_reaps_every_exited_child_but_never_waits_for_a_stuck_one() {
    // A `u32` exits on its `n`th poll; `u32::MAX` never does.
    let poll = |n: &mut u32| {
        *n = n.saturating_sub(1);
        *n == 0
    };
    let mut pending = vec![u32::MAX];
    pending.extend((0..100).map(|n| n % 3 + 1));
    (0..3).for_each(|_| process::sweep(&mut pending, poll));
    assert_eq!(pending, [u32::MAX - 3]);
}

#[test]
fn reaper_start_is_retried_after_a_failed_spawn_and_never_doubled() {
    let running = std::sync::Mutex::new(false);
    let mut spawns = 0;
    process::ensure_reaper(&running, || Err(io::Error::other("no threads")));
    for _ in 0..2 {
        process::ensure_reaper(&running, || {
            spawns += 1;
            Ok(())
        });
    }
    assert_eq!(spawns, 1);
}
