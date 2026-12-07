use evolgit_git::worktree::{parse_worktree_list, GitPath, WorktreeKind, WorktreeParseError};

const MAIN: &[u8] = b"worktree /repo\0HEAD abc123\0branch refs/heads/main\0\0";

#[test]
fn main_worktree() {
    let records = parse_worktree_list(MAIN).unwrap();
    assert_eq!(records.len(), 1);
    let main = &records[0];
    assert_eq!(main.kind, WorktreeKind::Main);
    assert_eq!(main.path, GitPath::from("/repo"));
    assert_eq!(main.head.as_deref(), Some("abc123"));
    assert_eq!(main.branch.as_deref(), Some("refs/heads/main"));
    assert!(!main.detached);
    assert_eq!(main.locked, None);
    assert_eq!(main.prunable, None);
    assert!(main.unknown_attributes.is_empty());
}

#[test]
fn main_then_linked() {
    let bytes = [
        MAIN,
        b"worktree /linked\0HEAD def456\0branch refs/heads/topic\0\0",
    ]
    .concat();
    let records = parse_worktree_list(&bytes).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].kind, WorktreeKind::Main);
    assert_eq!(records[1].kind, WorktreeKind::Linked);
    assert_eq!(records[1].path.as_bytes(), b"/linked");
}

#[test]
fn bare_repository() {
    let bytes = [b"worktree /repo.git\0bare\0\0".as_slice(), MAIN].concat();
    let records = parse_worktree_list(&bytes).unwrap();
    assert_eq!(records[0].kind, WorktreeKind::Bare);
    assert_eq!(records[0].head, None);
    assert_eq!(records[0].branch, None);
    assert_eq!(records[1].kind, WorktreeKind::Linked);
}

#[test]
fn detached_head() {
    let records = parse_worktree_list(b"worktree /repo\0HEAD abc123\0detached\0\0").unwrap();
    assert!(records[0].detached);
    assert_eq!(records[0].head.as_deref(), Some("abc123"));
    assert_eq!(records[0].branch, None);
}

#[test]
fn locked_with_reason() {
    let records =
        parse_worktree_list(b"worktree /repo\0HEAD abc123\0locked reason \xff\nsecond line\0\0")
            .unwrap();
    let lock = records[0].locked.as_ref().unwrap();
    assert_eq!(lock.reason.as_deref(), Some("reason \u{fffd}\nsecond line"));
}

#[test]
fn locked_without_reason() {
    let records = parse_worktree_list(b"worktree /repo\0HEAD abc123\0locked\0\0").unwrap();
    assert_eq!(records[0].locked.as_ref().unwrap().reason, None);
}

#[test]
fn prunable_with_reason() {
    let records =
        parse_worktree_list(b"worktree /repo\0HEAD abc123\0prunable missing gitdir\0\0").unwrap();
    let prunable = records[0].prunable.as_ref().unwrap();
    assert_eq!(prunable.reason.as_deref(), Some("missing gitdir"));
}

#[test]
fn prunable_without_reason() {
    let records = parse_worktree_list(b"worktree /repo\0HEAD abc123\0prunable\0\0").unwrap();
    assert_eq!(records[0].prunable.as_ref().unwrap().reason, None);
}

#[test]
fn path_preserves_unusual_bytes() {
    let bytes = b"/space here\n\xff\xfe";
    let input = [b"worktree ".as_slice(), bytes, b"\0HEAD abc123\0\0"].concat();
    let records = parse_worktree_list(&input).unwrap();
    let path = &records[0].path;
    assert_eq!(path, &GitPath::from(bytes.to_vec()));
    assert_eq!(path.as_bytes(), bytes);
}

#[test]
fn empty_input() {
    assert_eq!(parse_worktree_list(b"").unwrap(), []);
}

#[test]
fn truncated_record() {
    for suffix in [
        b"worktree /linked\0HEAD abc123".as_slice(),
        b"worktree /linked\0",
    ] {
        let bytes = [MAIN, suffix].concat();
        assert_eq!(
            parse_worktree_list(&bytes),
            Err(WorktreeParseError::TruncatedRecord { record: 1 })
        );
    }
}

#[test]
fn missing_path() {
    for bytes in [b"HEAD abc123\0\0".as_slice(), b"worktree \0\0", b"\0\0"] {
        assert_eq!(
            parse_worktree_list(bytes),
            Err(WorktreeParseError::MissingPath { record: 0 })
        );
    }
}

#[test]
fn duplicate_attribute() {
    for (lines, attribute) in [
        (b"worktree /other\0".as_slice(), "worktree"),
        (b"HEAD abc123\0HEAD def456\0", "HEAD"),
        (
            b"branch refs/heads/main\0branch refs/heads/topic\0",
            "branch",
        ),
        (b"bare\0bare\0", "bare"),
        (b"detached\0detached\0", "detached"),
        (b"locked\0locked twice\0", "locked"),
        (b"prunable\0prunable twice\0", "prunable"),
    ] {
        let bytes = [b"worktree /repo\0", lines, b"\0"].concat();
        assert_eq!(
            parse_worktree_list(&bytes),
            Err(WorktreeParseError::DuplicateAttribute {
                record: 0,
                attribute
            })
        );
    }
}

#[test]
fn malformed_known_attribute_is_not_a_future_attribute() {
    for line in [
        b"HEAD".as_slice(),
        b"branch ",
        b"bare unexpected",
        b"detached unexpected",
    ] {
        let bytes = [b"worktree /repo\0".as_slice(), line, b"\0\0"].concat();
        assert!(matches!(
            parse_worktree_list(&bytes),
            Err(WorktreeParseError::InvalidAttribute { record: 0, .. })
        ));
    }
}

#[test]
fn unknown_attributes_are_kept_in_order() {
    let records =
        parse_worktree_list(b"worktree /repo\0future-flag\0HEAD abc123\0future-value \xff\0\0")
            .unwrap();
    assert_eq!(records[0].head.as_deref(), Some("abc123"));
    assert_eq!(
        records[0].unknown_attributes,
        ["future-flag", "future-value \u{fffd}"]
    );
}
