use super::*;
use std::{collections::BTreeMap, ffi::OsStr, process::Command};

fn plan(message: &str) -> CommitPlan {
    CommitPlan {
        message: message.into(),
        ..CommitPlan::default()
    }
}

fn args(plan: &CommitPlan) -> Vec<String> {
    plan.args().unwrap()
}

fn co_author(name: &str, email: &str) -> CoAuthor {
    CoAuthor {
        name: name.into(),
        email: email.into(),
    }
}

#[test]
fn plain_commit_sends_the_message_on_stdin_and_nothing_else() {
    assert_eq!(args(&plan("subject")), ["commit", "-F", "-"]);
}

#[test]
fn each_option_maps_to_exactly_its_flag() {
    let base = plan("subject");
    let cases: Vec<(CommitPlan, Vec<&str>)> = vec![
        (
            CommitPlan {
                mode: CommitMode::Amend,
                ..base.clone()
            },
            vec!["--amend"],
        ),
        (
            CommitPlan {
                mode: CommitMode::Reword,
                ..base.clone()
            },
            vec!["--amend", "--only"],
        ),
        (
            CommitPlan {
                mode: CommitMode::Amend,
                reset_author: true,
                ..base.clone()
            },
            vec!["--amend", "--reset-author"],
        ),
        (
            CommitPlan {
                mode: CommitMode::Reword,
                reset_author: true,
                ..base.clone()
            },
            vec!["--amend", "--only", "--reset-author"],
        ),
        (
            CommitPlan {
                skip_hooks: true,
                ..base.clone()
            },
            vec!["--no-verify"],
        ),
        (
            CommitPlan {
                sign_off: true,
                ..base.clone()
            },
            vec!["-s"],
        ),
        (
            CommitPlan {
                signing: Signing::FollowConfig,
                ..base.clone()
            },
            vec![],
        ),
        (
            CommitPlan {
                signing: Signing::Sign,
                ..base.clone()
            },
            vec!["-S"],
        ),
        (
            CommitPlan {
                signing: Signing::NoSign,
                ..base.clone()
            },
            vec!["--no-gpg-sign"],
        ),
        (
            CommitPlan {
                allow_empty: true,
                ..base.clone()
            },
            vec!["--allow-empty"],
        ),
        (
            CommitPlan {
                co_authors: vec![co_author("Example User", "user@example.invalid")],
                ..base.clone()
            },
            vec![],
        ),
    ];
    for (plan, flags) in cases {
        let mut expected = vec!["commit", "-F", "-"];
        expected.extend(flags);
        assert_eq!(args(&plan), expected, "{plan:?}");
    }
}

#[test]
fn every_option_together_keeps_a_fixed_order_and_co_authors_never_reach_the_argv() {
    let plan = CommitPlan {
        message: "subject".into(),
        mode: CommitMode::Reword,
        reset_author: true,
        skip_hooks: true,
        sign_off: true,
        signing: Signing::Sign,
        allow_empty: true,
        co_authors: vec![
            co_author("Example User", "user@example.invalid"),
            co_author("Other User", "other@example.invalid"),
        ],
    };
    assert_eq!(
        args(&plan),
        [
            "commit",
            "-F",
            "-",
            "--amend",
            "--only",
            "--reset-author",
            "--no-verify",
            "-s",
            "-S",
            "--allow-empty",
        ]
    );
}

#[test]
fn the_message_is_never_part_of_the_argv() {
    let secret = "private subject\n\nprivate body";
    let argv = CommitRunner::new()
        .argv(Path::new("repo"), &plan(secret))
        .unwrap();
    assert!(argv
        .iter()
        .all(|arg| !arg.to_string_lossy().contains("private")));
}

#[test]
fn argv_puts_the_global_options_and_the_directory_before_commit() {
    let argv = CommitRunner::new()
        .argv(Path::new("repo with spaces"), &plan("subject"))
        .unwrap();
    assert_eq!(
        argv,
        [
            "-c",
            "color.ui=false",
            "--no-pager",
            "-C",
            "repo with spaces",
            "commit",
            "-F",
            "-"
        ]
        .map(OsString::from)
    );
    assert!(!argv.iter().any(|arg| arg == "--no-optional-locks"));
}

#[test]
fn command_is_the_argv_array_on_the_configured_program() {
    let runner = CommitRunner::new().with_program(PathBuf::from("/opt/git/bin/git"));
    let plan = CommitPlan {
        mode: CommitMode::Amend,
        ..plan("subject")
    };
    let command = runner.command(Path::new("repo"), &plan).unwrap();
    assert_eq!(command.get_program(), "/opt/git/bin/git");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        runner.argv(Path::new("repo"), &plan).unwrap()
    );
}

#[test]
fn command_sanitises_the_repository_environment_and_leaves_the_rest_alone() {
    let command = CommitRunner::new()
        .command(Path::new("."), &plan("subject"))
        .unwrap();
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
    assert_eq!(
        env.get(OsStr::new("GIT_TERMINAL_PROMPT")),
        Some(&Some(OsStr::new("0")))
    );
    // Hooks run in the user's locale, a commit takes the index lock, and
    // nothing here parses localized Git output.
    for untouched in [
        "LC_ALL",
        "LANG",
        "GIT_OPTIONAL_LOCKS",
        "GIT_NO_LAZY_FETCH",
        "GIT_CONFIG_GLOBAL",
    ] {
        assert!(!env.contains_key(OsStr::new(untouched)), "{untouched}");
    }
}

#[test]
fn an_invalid_plan_builds_no_argv_and_no_command() {
    let runner = CommitRunner::new();
    let invalid = plan("  \n\t");
    assert_eq!(invalid.args(), Err(PlanError::EmptyMessage));
    assert_eq!(
        runner.argv(Path::new("."), &invalid),
        Err(PlanError::EmptyMessage)
    );
    assert_eq!(
        runner.command(Path::new("."), &invalid).err(),
        Some(PlanError::EmptyMessage)
    );
}

#[test]
fn validation_rejects_what_git_would_misread() {
    let nul = plan("subject\0hidden");
    assert_eq!(nul.validate(), Err(PlanError::MessageContainsNul));

    let reset = CommitPlan {
        reset_author: true,
        ..plan("subject")
    };
    assert_eq!(reset.validate(), Err(PlanError::ResetAuthorWithoutAmend));

    for (index, bad) in [
        co_author("", "a@example.invalid"),
        co_author("Example User", ""),
        co_author("Example User <x>", "a@example.invalid"),
        co_author(
            "Example User\nSigned-off-by: Signing User <signer@example.invalid>",
            "a@example.invalid",
        ),
        co_author("Example User", "a@example.invalid>"),
        co_author("Example User", "a @example.invalid"),
        co_author("Example User", "a@exa\tmple.invalid"),
    ]
    .into_iter()
    .enumerate()
    {
        let plan = CommitPlan {
            co_authors: vec![co_author("Fine", "fine@example.invalid"), bad.clone()],
            ..plan("subject")
        };
        assert_eq!(
            plan.validate(),
            Err(PlanError::InvalidCoAuthor { index: 1 }),
            "case {index}: {bad:?}"
        );
    }
}

#[test]
fn validation_accepts_unicode_text_and_a_message_without_final_newline() {
    let plan = CommitPlan {
        message: "Añadir 日本語 ✓".into(),
        co_authors: vec![co_author("Other Usér", "othér@example.invalid")],
        ..CommitPlan::default()
    };
    assert_eq!(plan.validate(), Ok(()));
}

#[test]
fn co_author_parses_name_and_email() {
    assert_eq!(
        CoAuthor::parse("  Example User <user@example.invalid> "),
        Ok(co_author("Example User", "user@example.invalid"))
    );
    for bad in [
        "",
        "Example User",
        "<user@example.invalid>",
        "Example User <>",
        "Example User user@example.invalid",
        "Example User <user@example.invalid> trailing",
        "Example User <a@x.invalid>\nOther User <b@x.invalid>",
    ] {
        assert_eq!(
            CoAuthor::parse(bad),
            Err(PlanError::CoAuthorFormat),
            "{bad:?}"
        );
    }
}

fn with_authors(message: &str, names: &[&str]) -> String {
    let co_authors = names
        .iter()
        .map(|name| co_author(name, "x@example.invalid"))
        .collect();
    CommitPlan {
        co_authors,
        ..plan(message)
    }
    .final_message()
    .unwrap()
}

#[test]
fn the_final_message_is_the_typed_message_when_there_are_no_co_authors() {
    for message in ["subject", "subject\n", "s\n\n  indented\n\n\n", "s\r\nb"] {
        assert_eq!(with_authors(message, &[]), message);
    }
}

#[test]
fn co_authors_form_a_trailer_block_after_the_body() {
    let (example_trailer, other_trailer) = (
        "Co-authored-by: Example User <x@example.invalid>",
        "Co-authored-by: Other User <x@example.invalid>",
    );
    for (message, expected) in [
        ("subject", format!("subject\n\n{example_trailer}\n{other_trailer}\n")),
        ("s\n\nbody\n\n\n", format!("s\n\nbody\n\n{example_trailer}\n{other_trailer}\n")),
        // A first paragraph that looks like a trailer is still a subject.
        ("Fixes: 1", format!("Fixes: 1\n\n{example_trailer}\n{other_trailer}\n")),
        // An existing trailer block is extended, not followed by a second one.
        (
            "s\n\nbody\n\nSigned-off-by: Signing User <signer@example.invalid>\n  more",
            format!("s\n\nbody\n\nSigned-off-by: Signing User <signer@example.invalid>\n  more\n{example_trailer}\n{other_trailer}\n"),
        ),
        // Prose in the last paragraph is not a trailer block.
        (
            "s\n\nSee Fixes: 1 now",
            format!("s\n\nSee Fixes: 1 now\n\n{example_trailer}\n{other_trailer}\n"),
        ),
    ] {
        assert_eq!(
            with_authors(message, &["Example User", "Other User"]),
            expected,
            "{message:?}"
        );
    }
}

#[test]
fn leading_blank_lines_never_make_the_subject_part_of_the_trailer_block() {
    let example_trailer = "Co-authored-by: Example User <x@example.invalid>";
    // Git strips leading blank lines, so "Fix: crash" is the subject.
    for message in ["\nFix: crash", "\n\n  \nFix: crash\n", "\r\nFix: crash"] {
        assert_eq!(
            with_authors(message, &["Example User"]),
            format!("Fix: crash\n\n{example_trailer}\n"),
            "{message:?}"
        );
    }
    assert_eq!(
        with_authors("\n\ns\n\nSigned-off-by: E <e@x.invalid>", &["Example User"]),
        format!("s\n\nSigned-off-by: E <e@x.invalid>\n{example_trailer}\n")
    );
    // Indentation of the first line is the user's, not a blank line.
    assert_eq!(
        with_authors("\n  indented", &["Example User"]),
        format!("  indented\n\n{example_trailer}\n")
    );
}

#[test]
fn a_co_author_line_is_added_once() {
    let example_trailer = "Co-authored-by: Example User <x@example.invalid>";
    // Already in the message, and requested twice: nothing to add, so it is sent as typed.
    let typed = format!("s\n\nb\n\n{example_trailer}");
    assert_eq!(
        with_authors(&typed, &["Example User", "Example User"]),
        typed
    );
    assert_eq!(
        with_authors("s", &["Example User", "Example User"]),
        format!("s\n\n{example_trailer}\n")
    );
}

#[test]
fn an_invalid_plan_has_no_final_message() {
    assert_eq!(plan(" ").final_message(), Err(PlanError::EmptyMessage));
}

#[test]
fn the_commit_and_the_read_only_runner_remove_the_same_repository_variables() {
    let removed = |command: &Command| -> Vec<_> {
        command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_owned())
            .collect()
    };
    let commit = CommitRunner::new()
        .command(Path::new("."), &plan("subject"))
        .unwrap();
    let read_only = crate::GitRunner::new().command(Path::new("."), &["--version"]);
    assert!(!removed(&commit).is_empty());
    assert_eq!(removed(&commit), removed(&read_only));
}
