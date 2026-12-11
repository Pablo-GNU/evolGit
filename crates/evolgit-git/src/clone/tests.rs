//! Unit tests for the clone plan, the progress parser and the failure kinds.
//!
//! The lines the parser is fed were recorded from Git 2.53 cloning a
//! `file://` URL with `--progress` and `LC_ALL=C`; the failure texts were
//! recorded from the messages of the same Git.

use super::{
    classify, progress::Parser, CloneFailure, ClonePhase, ClonePlan, ClonePlanError, CloneRunner,
    CloneSource, PhaseUpdate, Transport,
};
use std::path::PathBuf;

fn source(url: &str) -> CloneSource {
    CloneSource::parse(url).unwrap_or_else(|error| panic!("parse {url:?}: {error}"))
}

fn updates(parser: &mut Parser, text: &str) -> Vec<PhaseUpdate> {
    parser.feed(text.as_bytes())
}

#[test]
fn parses_the_transports_the_board_offers() {
    for (url, transport) in [
        (
            "https://git.example.invalid/owner/repo.git",
            Transport::Https,
        ),
        ("http://git.example.invalid/owner/repo.git", Transport::Http),
        ("git://git.example.invalid/owner/repo.git", Transport::Git),
        ("file:///srv/repo.git", Transport::File),
        ("/srv/repo.git", Transport::Path),
        ("./repo", Transport::Path),
        ("~/repo", Transport::Path),
        ("\\\\server\\share\\repo", Transport::Path),
        ("C:\\Users\\me\\repo", Transport::Path),
        ("C:/Users/me/repo", Transport::Path),
        ("repo", Transport::Path),
    ] {
        assert_eq!(source(url).transport, transport, "{url}");
        if transport != Transport::Ssh {
            assert_eq!(source(url).ssh, None, "{url}");
        }
    }
}

#[test]
fn parses_the_ssh_forms_with_their_host_and_port() {
    let scp = source("git@git.example.invalid:owner/repo.git");
    assert_eq!(scp.transport, Transport::Ssh);
    let remote = scp
        .ssh
        .as_ref()
        .unwrap_or_else(|| panic!("no remote for {scp:?}"));
    assert_eq!(remote.host, "git.example.invalid");
    assert_eq!(remote.port, 22);
    assert_eq!(remote.user.as_deref(), Some("git"));

    let scheme = source("ssh://git@git.example.invalid:2222/owner/repo.git");
    assert_eq!(scheme.transport, Transport::Ssh);
    let remote = scheme
        .ssh
        .as_ref()
        .unwrap_or_else(|| panic!("no remote for {scheme:?}"));
    assert_eq!(remote.port, 2222);

    // The URL Git receives is the text as typed, trimmed of surrounding blanks.
    assert_eq!(source("  ssh://host/repo.git  ").url, "ssh://host/repo.git");
}

#[test]
fn refuses_a_source_that_cannot_be_used() {
    assert_eq!(CloneSource::parse("   "), Err(ClonePlanError::EmptySource));
    assert!(matches!(
        CloneSource::parse("ftp://host/repo.git"),
        Err(ClonePlanError::UnsupportedScheme { .. })
    ));
    assert!(matches!(
        CloneSource::parse("ssh://host:0/repo.git"),
        Err(ClonePlanError::InvalidSource { .. })
    ));
    // A newline would reach Git as part of one argv element.
    assert!(matches!(
        CloneSource::parse("https://host/repo\n.git"),
        Err(ClonePlanError::InvalidSource { .. })
    ));
}

#[test]
fn the_folder_is_one_plain_name() {
    for name in ["repo", "my repo", "repo.git", ".hidden", "café"] {
        assert!(
            ClonePlan::new("https://host/repo.git", "/tmp/ev", name).is_ok(),
            "{name:?}"
        );
    }
    for name in ["", ".", "..", "a/b", "a\\b", "a\nb", "a\tb"] {
        assert!(
            matches!(
                ClonePlan::new("https://host/repo.git", "/tmp/ev", name),
                Err(ClonePlanError::InvalidFolder { .. })
            ),
            "{name:?}"
        );
    }
}

#[test]
fn the_destination_is_the_folder_inside_the_parent() {
    let plan = ClonePlan::new("https://host/repo.git", "/tmp/ev", "repo").unwrap();
    assert_eq!(plan.destination(), PathBuf::from("/tmp/ev/repo"));
    assert_eq!(plan.folder, "repo");
    assert_eq!(plan.parent, PathBuf::from("/tmp/ev"));
    assert!(matches!(
        ClonePlan::new("https://host/repo.git", "", "repo"),
        Err(ClonePlanError::EmptyParent)
    ));
}

#[test]
fn the_argv_is_one_array_with_the_url_and_the_folder_after_a_separator() {
    let plan = ClonePlan::new("https://host/owner/repo.git", "/tmp/ev", "repo").unwrap();
    let argv: Vec<String> = CloneRunner::new()
        .argv(&plan)
        .into_iter()
        .map(|arg| arg.into_string().unwrap())
        .collect();
    assert_eq!(
        argv,
        [
            "-c",
            "color.ui=false",
            "-c",
            "credential.interactive=never",
            "--no-pager",
            "-C",
            "/tmp/ev",
            "clone",
            "--progress",
            "--",
            "https://host/owner/repo.git",
            "repo",
        ]
    );
}

#[test]
fn parses_the_progress_lines_git_prints() {
    let mut parser = Parser::new();
    assert_eq!(updates(&mut parser, "Cloning into 'repo'...\n"), []);
    assert_eq!(
        updates(
            &mut parser,
            "remote: Enumerating objects: 35, done.        \n"
        ),
        []
    );
    assert_eq!(
        updates(
            &mut parser,
            "remote: Counting objects:  20% (7/35)        \r"
        ),
        [PhaseUpdate {
            phase: ClonePhase::Counting,
            percent: 20,
            items: Some((7, 35)),
        }]
    );
    assert_eq!(
        updates(
            &mut parser,
            "remote: Compressing objects: 100% (4/4), done.        \n"
        ),
        [PhaseUpdate {
            phase: ClonePhase::Compressing,
            percent: 100,
            items: Some((4, 4)),
        }]
    );
    assert_eq!(
        updates(
            &mut parser,
            "remote: Total 35 (delta 1), reused 0 (delta 0), pack-reused 0\n"
        ),
        []
    );
    assert_eq!(
        updates(&mut parser, "Receiving objects:   2% (1/35)\r"),
        [PhaseUpdate {
            phase: ClonePhase::Receiving,
            percent: 2,
            items: Some((1, 35)),
        }]
    );
    assert_eq!(
        updates(
            &mut parser,
            "Receiving objects: 100% (11/11), 2.00 KiB | 1.00 MiB/s, done.\n"
        ),
        [PhaseUpdate {
            phase: ClonePhase::Receiving,
            percent: 100,
            items: Some((11, 11)),
        }]
    );
    assert_eq!(
        updates(&mut parser, "Resolving deltas:   0% (0/1)\r"),
        [PhaseUpdate {
            phase: ClonePhase::ResolvingDeltas,
            percent: 0,
            items: Some((0, 1)),
        }]
    );
    assert_eq!(
        updates(&mut parser, "Updating files:  53% (10/19)\r"),
        [PhaseUpdate {
            phase: ClonePhase::UpdatingFiles,
            percent: 53,
            items: Some((10, 19)),
        }]
    );
    assert_eq!(
        updates(&mut parser, "Checking out files: 100% (3/3), done.\n"),
        [PhaseUpdate {
            phase: ClonePhase::UpdatingFiles,
            percent: 100,
            items: Some((3, 3)),
        }]
    );
    // Anything else on stderr is output, not a phase.
    assert_eq!(updates(&mut parser, "\r\n\r\n"), []);
    assert_eq!(updates(&mut parser, "fatal: something else\n"), []);
}

#[test]
fn a_phase_split_across_chunks_is_parsed_once() {
    let mut parser = Parser::new();
    assert_eq!(updates(&mut parser, "Receiving ob"), []);
    assert_eq!(updates(&mut parser, "jects:  2"), []);
    assert_eq!(
        updates(&mut parser, "7% (3/11)\r"),
        [PhaseUpdate {
            phase: ClonePhase::Receiving,
            percent: 27,
            items: Some((3, 11)),
        }]
    );
    // The last line may end without a separator.
    assert_eq!(
        updates(&mut parser, "Resolving deltas: 100% (2/2), done."),
        []
    );
    assert_eq!(
        parser.finish(),
        Some(PhaseUpdate {
            phase: ClonePhase::ResolvingDeltas,
            percent: 100,
            items: Some((2, 2)),
        })
    );
    assert_eq!(parser.finish(), None);
}

#[test]
fn the_pending_buffer_stays_bounded() {
    let mut parser = Parser::new();
    let mut chunk = vec![b'x'; 4 * super::progress::MAX_PENDING];
    chunk.extend_from_slice(b"\rReceiving objects: 100% (1/1), done.\r");
    let updates = parser.feed(&chunk);
    assert!(parser.pending.len() <= super::progress::MAX_PENDING);
    assert_eq!(
        updates,
        [PhaseUpdate {
            phase: ClonePhase::Receiving,
            percent: 100,
            items: Some((1, 1)),
        }]
    );
}

#[test]
fn classifies_the_failures_git_reports() {
    for (stderr, expected) in [
        (
            "fatal: could not read Username for 'https://git.example.invalid': \
             terminal prompts disabled\n",
            CloneFailure::Authentication,
        ),
        (
            "git@git.example.invalid: Permission denied (publickey).\n\
             fatal: Could not read from remote repository.\n",
            CloneFailure::Authentication,
        ),
        (
            "remote: Repository not found.\n\
             fatal: repository 'https://git.example.invalid/owner/repo.git/' not found\n",
            CloneFailure::NotFound,
        ),
        (
            "fatal: repository '/srv/missing.git' does not exist\n",
            CloneFailure::NotFound,
        ),
        (
            "fatal: destination path 'repo' already exists and is not an empty directory.\n",
            CloneFailure::DestinationExists,
        ),
        (
            "Host key verification failed.\nfatal: Could not read from remote repository.\n",
            CloneFailure::HostKey,
        ),
        (
            "WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!\n\
             Host key verification failed.\n",
            CloneFailure::HostKey,
        ),
        (
            "fatal: unable to access 'https://git.example.invalid/owner/repo.git/': \
             Could not resolve host: git.example.invalid\n",
            CloneFailure::Network,
        ),
        (
            "ssh: connect to host git.example.invalid port 22: Connection refused\n\
             fatal: Could not read from remote repository.\n",
            CloneFailure::Network,
        ),
        ("fatal: something else entirely\n", CloneFailure::Other),
        ("", CloneFailure::Other),
    ] {
        assert_eq!(classify(stderr.as_bytes()), expected, "{stderr:?}");
    }
}

#[test]
fn a_clone_status_reports_its_own_kind_name() {
    assert_eq!(CloneFailure::Authentication.kind(), "authentication");
    assert_eq!(CloneFailure::Network.kind(), "network");
    assert_eq!(CloneFailure::NotFound.kind(), "not_found");
    assert_eq!(CloneFailure::DestinationExists.kind(), "destination_exists");
    assert_eq!(CloneFailure::HostKey.kind(), "host_key");
    assert_eq!(CloneFailure::Other.kind(), "other");
}
