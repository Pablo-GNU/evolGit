use super::*;

#[test]
fn quoting_keeps_plain_words_and_quotes_what_a_shell_would_split_or_expand() {
    for (arg, shown) in [
        ("commit", "commit"),
        ("-F", "-F"),
        ("-", "-"),
        ("color.ui=false", "color.ui=false"),
        ("/home/user/repo", "/home/user/repo"),
        ("", "''"),
        ("/home/user/my work/my repo", "'/home/user/my work/my repo'"),
        ("it's", "'it'\\''s'"),
        ("say \"hi\"", "'say \"hi\"'"),
        ("$HOME `x` a;b", "'$HOME `x` a;b'"),
        (
            "Co-authored-by: Example Usér <user@example.invalid>",
            "'Co-authored-by: Example Usér <user@example.invalid>'",
        ),
        ("café", "café"),
        ("日本語", "日本語"),
        ("two\nlines", "'two\nlines'"),
    ] {
        assert_eq!(shell_quote(arg), shown, "{arg:?}");
    }
}

fn head(oid: &str) -> Head {
    Ok(Some(oid.into()))
}

fn map(status: CommitStatus, before: Option<&str>, after: Head) -> CommitResult {
    map_status(status, false, before, || after)
}

#[test]
fn outcomes_map_to_typed_results() {
    assert_eq!(
        map(CommitStatus::Committed, Some("a"), head("b")),
        CommitResult::Committed {
            head: head("b"),
            cancel_incomplete: false
        }
    );
    assert_eq!(
        map_status(CommitStatus::Committed, true, Some("a"), || head("b")),
        CommitResult::Committed {
            head: head("b"),
            cancel_incomplete: true
        }
    );
}

#[test]
fn only_outcomes_that_report_head_read_it() {
    let no_read = || -> Head { panic!("HEAD must not be read") };
    assert_eq!(
        map_status(
            CommitStatus::Failed { code: Some(1) },
            false,
            Some("a"),
            no_read
        ),
        CommitResult::Failed { code: Some(1) }
    );
    let reword = CommitStatus::RewordChangedTree {
        new_head: "c".into(),
    };
    assert_eq!(
        map_status(reword, false, Some("a"), no_read),
        CommitResult::RewordChangedTree {
            new_head: "c".into()
        }
    );
}

#[test]
fn cancel_reports_head_movement_not_a_created_commit() {
    // A HEAD moved backwards, as by another process's soft reset, is only movement.
    for (before, after, moved) in [
        (Some("a"), head("a"), Some(false)),
        (Some("a"), head("b"), Some(true)),
        (Some("b"), head("a"), Some(true)),
        (Some("a"), Err(CoreError::NotARepository), None),
    ] {
        assert_eq!(
            map(CommitStatus::Cancelled, before, after.clone()),
            CommitResult::Cancelled {
                head: after.clone(),
                head_moved: moved
            }
        );
        assert_eq!(
            map(CommitStatus::CancelIncomplete, before, after.clone()),
            CommitResult::CancelIncomplete {
                head: after,
                head_moved: moved
            }
        );
    }
}

#[test]
fn a_failed_head_read_keeps_the_write_outcome() {
    let err = || Err(CoreError::NotARepository);
    assert_eq!(
        map(CommitStatus::Committed, Some("a"), err()),
        CommitResult::Committed {
            head: err(),
            cancel_incomplete: false
        }
    );
}
