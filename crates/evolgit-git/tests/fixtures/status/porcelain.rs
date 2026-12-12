use evolgit_git::status::{
    parse_status, AheadBehind, BranchHead, ChangeKind, ConflictKind, GitPath, RenameKind,
    StatusEntry, StatusParseError, StatusReport, Submodule, Xy,
};
use ChangeKind::*;

const CHANGES: &[u8] = b"1 MM SCMU 100644 100755 100644 abc def both\0\
    1 TD N... 100644 100644 000000 abc def deleted\0\
    2 R. N... 100644 100644 100644 abc def R100 new name\0old name\0\
    2 C. S... 100644 100644 100644 abc def C83 copy\0source\0\
    u UU N... 100644 100755 100644 100644 abc def abc conflict\0\
    ?  untracked path\n\xff\0! ignored\0";

#[test]
fn headers() {
    let report = parse_status(
        b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0\
          # branch.ab +12 -3\0# future value with spaces\0",
    )
    .unwrap();
    assert_eq!(report.branch.oid.as_deref(), Some("abc"));
    assert_eq!(report.branch.head, BranchHead::Named("main".into()));
    assert_eq!(report.branch.upstream.as_deref(), Some("origin/main"));
    assert_eq!(
        report.branch.ahead_behind,
        Some(AheadBehind {
            ahead: 12,
            behind: 3
        })
    );
    assert_eq!(report.unknown_headers, ["# future value with spaces"]);

    let initial = parse_status(b"# branch.oid (initial)\0# branch.head topic\0").unwrap();
    assert_eq!(initial.branch.oid, None);
    assert_eq!(initial.branch.head, BranchHead::Named("topic".into()));
    assert_eq!(initial.branch.upstream, None);
    assert_eq!(initial.branch.ahead_behind, None);
    let detached = parse_status(b"# branch.head (detached)\0").unwrap();
    assert_eq!(detached.branch.head, BranchHead::Detached);
}

#[test]
fn empty_input() {
    assert_eq!(parse_status(b"").unwrap(), StatusReport::default());
    assert_eq!(StatusReport::default().branch.head, BranchHead::Unknown);
}

#[test]
fn entries_and_path_bytes() {
    let report = parse_status(CHANGES).unwrap();
    let [ordinary, deleted, rename, copy, conflict, untracked, ignored] = report.entries.as_slice()
    else {
        panic!("unexpected entries: {:?}", report.entries);
    };
    assert!(matches!(ordinary, StatusEntry::Ordinary {
        xy: Xy { index: Modified, worktree: Modified },
        submodule: Submodule::State { commit_changed: true, tracked_changes: true, untracked_changes: true },
        modes: [0o100644, 0o100755, 0o100644], oids, path,
    } if oids == &["abc", "def"] && path.as_bytes() == b"both"));
    assert!(matches!(
        deleted,
        StatusEntry::Ordinary {
            xy: Xy {
                index: TypeChanged,
                worktree: Deleted
            },
            submodule: Submodule::None,
            ..
        }
    ));
    assert!(matches!(rename, StatusEntry::Renamed {
        kind: RenameKind::Renamed, score: 100, path, original_path, ..
    } if path.as_bytes() == b"new name" && original_path.as_bytes() == b"old name"));
    assert!(matches!(copy, StatusEntry::Renamed {
        kind: RenameKind::Copied, score: 83, original_path, ..
    } if original_path.as_bytes() == b"source"));
    assert!(matches!(conflict, StatusEntry::Unmerged {
        xy: Xy { index: UpdatedUnmerged, worktree: UpdatedUnmerged },
        modes: [0o100644, 0o100755, 0o100644, 0o100644], oids, ..
    } if oids == &["abc", "def", "abc"]));
    assert!(
        matches!(untracked, StatusEntry::Untracked { path } if path.as_bytes() == b" untracked path\n\xff")
    );
    assert!(matches!(ignored, StatusEntry::Ignored { path } if path.as_bytes() == b"ignored"));
}

#[test]
fn truncated_rename() {
    let rename = b"2 R. N... 100644 100644 100644 abc def R100 new\0";
    for suffix in [b"".as_slice(), b"old", b"\0"] {
        assert_eq!(
            parse_status(&[rename, suffix].concat()),
            Err(StatusParseError::TruncatedRename { index: 0 })
        );
    }
}

#[test]
fn malformed_records() {
    for record in [
        b"? x".as_slice(),
        b"? \0",
        b"1 ?. N... 100644 100644 100644 abc def p\0",
        b"1 .M S.X. 100644 100644 100644 abc def p\0",
        b"# branch.head\0",
        b"u MM N... 000000 000000 000000 100644 0 0 0 p\0",
    ] {
        let input = [b"# branch.head main\0", record].concat();
        assert!(matches!(
            parse_status(&input),
            Err(StatusParseError::MalformedEntry { index: 1, .. })
        ));
    }
}

#[test]
fn invalid_numbers() {
    for (input, field) in [
        (b"# branch.ab +4294967296 -0\0".as_slice(), "ahead"),
        (b"1 .M N... 100648 100644 100644 abc def p\0", "mode"),
        (
            b"2 R. N... 100644 100644 100644 abc def R101 new\0old\0",
            "score",
        ),
    ] {
        assert_eq!(
            parse_status(input),
            Err(StatusParseError::InvalidNumber { index: 0, field })
        );
    }
}

#[test]
fn unknown_entry() {
    assert_eq!(
        parse_status(b"x future\0"),
        Err(StatusParseError::UnknownEntryKind {
            index: 0,
            kind: b'x'
        })
    );
}

#[test]
fn groups_keep_both_sides_and_exclude_conflicts_and_ignored() {
    let groups = parse_status(CHANGES).unwrap().groups();
    let changes = |group: &[evolgit_git::status::FileChange]| {
        group
            .iter()
            .map(|change| {
                (
                    change.kind,
                    change.path.clone(),
                    change.original_path.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let path = GitPath::from;
    assert_eq!(
        changes(&groups.staged),
        [
            (Modified, path("both"), None),
            (TypeChanged, path("deleted"), None),
            (Renamed, path("new name"), Some(path("old name"))),
            (Copied, path("copy"), Some(path("source"))),
        ]
    );
    assert_eq!(
        changes(&groups.unstaged),
        [
            (Modified, path("both"), None),
            (Deleted, path("deleted"), None)
        ]
    );
    assert_eq!(
        groups.untracked,
        [GitPath::from(b" untracked path\n\xff".to_vec())]
    );
    assert_eq!(groups.conflicted.len(), 1);
    assert_eq!(groups.conflicted[0].kind, ConflictKind::BothModified);
    assert_eq!(groups.conflicted[0].path, path("conflict"));
}

#[test]
fn all_conflict_kinds() {
    use ConflictKind::*;
    for (xy, kind) in [
        ("DD", BothDeleted),
        ("AU", AddedByUs),
        ("UD", DeletedByThem),
        ("UA", AddedByThem),
        ("DU", DeletedByUs),
        ("AA", BothAdded),
        ("UU", BothModified),
    ] {
        let line = format!("u {xy} N... 000000 000000 000000 100644 0 0 0 path\0");
        assert_eq!(
            parse_status(line.as_bytes()).unwrap().groups().conflicted[0].kind,
            kind
        );
    }
}
