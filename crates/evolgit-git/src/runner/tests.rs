use super::*;
use std::ffi::OsString;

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
fn command_removes_inherited_config_variables() {
    use std::collections::BTreeMap;

    let inherited = [
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_KEY_0",
        "GIT_CONFIG_VALUE_0",
        "GIT_CONFIG_KEY_9",
        "git_config_value_10",
        "GIT_CONFIG_GLOBAL",
    ]
    .map(OsString::from);
    let command = GitRunner::new().command_with_inherited(Path::new("."), &[], inherited.clone());
    let env: BTreeMap<_, _> = command.get_envs().collect();
    for name in &inherited[..5] {
        assert_eq!(env.get(name.as_os_str()), Some(&None), "{name:?}");
    }
    // Other variables, such as the user's config location, are kept.
    assert!(!env.contains_key(inherited[5].as_os_str()));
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
fn missing_objects_only_from_git_own_diagnostic_lines() {
    let kind = |stderr: &str| {
        let failed = GitError::CommandFailed {
            code: Some(128),
            stderr: stderr.into(),
        };
        matches!(missing_objects(failed), GitError::MissingObjects { .. })
    };
    for positive in [
        "error: bad tree object HEAD",
        "fatal: lazy fetching disabled; some objects may not be available",
        "error: could not fetch 0123abcd from promisor remote",
        "warning: x\nerror: missing blob object 0123abcd\n",
    ] {
        assert!(kind(positive), "{positive}");
    }
    for negative in [
        "fatal: cannot change to '/tmp/x/promisor-wt': No such file or directory",
        "error: cannot stat 'promisor.txt'",
        "fatal: tracked/promisor.bin: clean filter 'req' failed",
        "fatal: tracked/bad tree object x: clean filter 'req' failed",
        "error: could not fetch 0123abcd from promisor remote: x",
        "error: tracked/lazy fetching disabled",
    ] {
        assert!(!kind(negative), "{negative}");
    }
}
