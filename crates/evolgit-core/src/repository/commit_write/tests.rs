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
        ("/home/example user/my repo", "'/home/example user/my repo'"),
        ("it's", "'it'\\''s'"),
        ("say \"hi\"", "'say \"hi\"'"),
        ("$HOME `x` a;b", "'$HOME `x` a;b'"),
        (
            "Co-authored-by: Example User <user@example.invalid>",
            "'Co-authored-by: Example User <user@example.invalid>'",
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

#[test]
fn outcomes_map_to_typed_results() {
    let map = map_status;
    assert_eq!(
        map(CommitStatus::Committed, Some("a"), head("b")),
        CommitResult::Committed { head: head("b") }
    );
    assert_eq!(
        map(CommitStatus::Failed { code: Some(1) }, Some("a"), head("a")),
        CommitResult::Failed { code: Some(1) }
    );
    assert_eq!(
        map(CommitStatus::Failed { code: None }, Some("a"), head("a")),
        CommitResult::Failed { code: None }
    );
    assert_eq!(
        map(
            CommitStatus::RewordChangedTree {
                new_head: "c".into()
            },
            Some("a"),
            head("c")
        ),
        CommitResult::RewordChangedTree {
            new_head: "c".into()
        }
    );
}

#[test]
fn cancel_reports_head_movement_not_a_created_commit() {
    let map = map_status;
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
    let committed = map_status(CommitStatus::Committed, Some("a"), err());
    assert_eq!(committed, CommitResult::Committed { head: err() });
}
