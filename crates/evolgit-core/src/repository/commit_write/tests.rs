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

fn head(oid: &str) -> Option<String> {
    Some(oid.into())
}

#[test]
fn outcomes_map_to_typed_results() {
    let map = |status, before: Option<&str>, after| map_status(status, before, after).unwrap();
    assert_eq!(
        map(CommitStatus::Committed, Some("a"), head("b")),
        CommitResult::Committed { head: "b".into() }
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
fn cancel_reports_whether_a_commit_was_created() {
    let map = |status, before: Option<&str>, after| map_status(status, before, after).unwrap();
    for (before, after, created) in [
        (Some("a"), head("a"), false),
        (Some("a"), head("b"), true),
        (None, None, false),
        (None, head("b"), true),
    ] {
        assert_eq!(
            map(CommitStatus::Cancelled, before, after.clone()),
            CommitResult::Cancelled {
                commit_created: created,
                head: after.clone()
            }
        );
        assert_eq!(
            map(CommitStatus::CancelIncomplete, before, after.clone()),
            CommitResult::CancelIncomplete {
                commit_created: created,
                head: after
            }
        );
    }
}

#[test]
fn a_commit_without_a_readable_head_is_an_error_not_a_success() {
    assert!(map_status(CommitStatus::Committed, Some("a"), None).is_err());
}
