//! Real Git on disposable repositories, with the user and system configuration isolated.

use super::*;
use crate::{CoreError, Repository, RepositoryService};
use evolgit_git::{
    path::GitPath,
    runner::{GpgFormat, SigningConfig},
    status::{BranchHead, ChangeKind},
};
use std::{
    env, fs,
    path::PathBuf,
    process::{self, Command},
    sync::Once,
    time::{SystemTime, UNIX_EPOCH},
};

fn isolate_git_config() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for (name, _) in env::vars_os() {
            if name
                .to_ascii_uppercase()
                .as_encoded_bytes()
                .starts_with(b"GIT_")
            {
                env::remove_var(name);
            }
        }
        let no_home = env::temp_dir().join("evolgit-core-commit-context-no-home");
        env::set_var("HOME", &no_home);
        env::set_var("USERPROFILE", &no_home);
        env::set_var("XDG_CONFIG_HOME", no_home.join("xdg"));
        env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        env::set_var(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        );
    });
}

/// Creates a directory no other fixture shares, even at the same clock reading.
fn unique_dir(nonce: u128) -> PathBuf {
    static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = env::temp_dir().join(format!(
        "evolgit-core-cc-{}-{nonce}-{sequence}",
        process::id()
    ));
    fs::create_dir(&dir).unwrap_or_else(|error| panic!("create {dir:?}: {error}"));
    dir
}

struct Fixture {
    dir: PathBuf,
    repo: PathBuf,
    service: RepositoryService,
}

impl Fixture {
    fn new() -> Self {
        isolate_git_config();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = unique_dir(nonce);
        let repo = dir.join("repo");
        fs::create_dir(&repo).unwrap_or_else(|error| panic!("create {repo:?}: {error}"));
        let fixture = Self {
            dir,
            repo,
            service: RepositoryService::new(),
        };
        fixture.git(&["init", "--template=", "-b", "main"]);
        fixture
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn write(&self, name: &str, content: &str) {
        fs::write(self.repo.join(name), content)
            .unwrap_or_else(|error| panic!("write {name}: {error}"));
    }

    fn identify(&self) {
        self.git(&["config", "user.name", "Example User"]);
        self.git(&["config", "user.email", "user@example.invalid"]);
    }

    fn open(&self) -> Repository {
        let path = self
            .repo
            .to_str()
            .unwrap_or_else(|| panic!("fixture path is not UTF-8"));
        self.service
            .open_repository(path)
            .unwrap_or_else(|error| panic!("open: {error}"))
    }

    fn context(&self) -> Result<CommitContext, CoreError> {
        let repo = self.open();
        let root: GitPath = repo.root.clone();
        self.service.commit_context(&repo, &root)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.dir) {
            assert!(
                std::thread::panicking(),
                "temporary repository cleanup: {error}"
            );
        }
    }
}

#[test]
fn fixtures_created_at_the_same_clock_reading_get_distinct_directories() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let created: Vec<Option<PathBuf>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..16).map(|_| scope.spawn(|| unique_dir(nonce))).collect();
        workers
            .into_iter()
            .map(|worker| worker.join().ok())
            .collect()
    });
    let dirs: Vec<&PathBuf> = created.iter().flatten().collect();
    for dir in &dirs {
        let _ = fs::remove_dir(dir);
    }
    let distinct: std::collections::BTreeSet<_> = dirs.iter().collect();
    assert_eq!(
        dirs.len(),
        created.len(),
        "a worker failed to create its directory"
    );
    assert_eq!(distinct.len(), dirs.len());
}

fn path_of(change: &FileChange) -> &str {
    std::str::from_utf8(change.path.as_bytes()).unwrap_or_default()
}

#[test]
fn summarises_only_the_staged_set_with_counts() {
    let fixture = Fixture::new();
    fixture.identify();
    for name in ["modified.txt", "deleted.txt", "renamed.txt", "unstaged.txt"] {
        fixture.write(name, &format!("{name} base\n"));
    }
    fixture.git(&["add", "."]);
    fixture.git(&["commit", "-m", "base"]);

    fixture.write("modified.txt", "changed\n");
    fixture.write("added.txt", "new\n");
    fixture.git(&["rm", "-q", "deleted.txt"]);
    fixture.git(&["mv", "renamed.txt", "renamed again.txt"]);
    fixture.git(&["add", "modified.txt", "added.txt"]);
    fixture.write("unstaged.txt", "not staged\n");
    fixture.write("untracked.txt", "untracked\n");

    let staged = fixture
        .context()
        .unwrap_or_else(|error| panic!("context: {error}"))
        .staged;
    let mut files: Vec<_> = staged
        .files
        .iter()
        .map(|file| (path_of(file), file.kind))
        .collect();
    files.sort_by_key(|(path, _)| *path);
    assert_eq!(
        files,
        [
            ("added.txt", ChangeKind::Added),
            ("deleted.txt", ChangeKind::Deleted),
            ("modified.txt", ChangeKind::Modified),
            ("renamed again.txt", ChangeKind::Renamed),
        ]
    );
    assert_eq!(
        staged.counts,
        StagedCounts {
            total: 4,
            added: 1,
            modified: 1,
            deleted: 1,
            renamed: 1,
            copied: 0,
            type_changed: 0,
        }
    );
}

#[test]
fn reports_the_tip_branch_identity_and_signing_together() {
    let fixture = Fixture::new();
    fixture.identify();
    fixture.git(&[
        "commit",
        "--allow-empty",
        "-m",
        "Tip subject",
        "-m",
        "Tip body",
    ]);
    fixture.git(&["config", "commit.gpgsign", "true"]);

    let context = fixture
        .context()
        .unwrap_or_else(|error| panic!("context: {error}"));
    assert_eq!(context.branch.head, BranchHead::Named("main".into()));
    assert_eq!(context.staged.counts.total, 0);
    let tip = context.tip.unwrap_or_else(|| panic!("no tip"));
    assert_eq!(context.branch.oid.as_deref(), Some(tip.sha.as_str()));
    assert_eq!(
        (tip.subject.as_str(), tip.body.as_str()),
        ("Tip subject", "Tip body")
    );
    assert!(!tip.published);
    assert_eq!(
        context.identity,
        Ok(AuthorIdentity {
            name: "Example User".into(),
            email: "user@example.invalid".into()
        })
    );
    assert_eq!(
        context.signing,
        SigningConfig {
            gpgsign: true,
            format: GpgFormat::OpenPgp,
            has_signing_key: false
        }
    );
}

#[test]
fn unborn_branch_stages_into_a_first_commit_without_a_tip() {
    let fixture = Fixture::new();
    fixture.identify();
    fixture.write("first.txt", "first\n");
    fixture.git(&["add", "first.txt"]);
    let context = fixture
        .context()
        .unwrap_or_else(|error| panic!("context: {error}"));
    assert_eq!(context.tip, None);
    assert_eq!(context.branch.oid, None);
    assert_eq!(context.branch.head, BranchHead::Named("main".into()));
    assert_eq!(context.staged.counts.added, 1);
}

#[test]
fn detached_head_keeps_its_tip_and_is_not_published() {
    let fixture = Fixture::new();
    fixture.identify();
    fixture.git(&["commit", "--allow-empty", "-m", "detached tip"]);
    fixture.git(&["switch", "--detach"]);
    let context = fixture
        .context()
        .unwrap_or_else(|error| panic!("context: {error}"));
    assert_eq!(context.branch.head, BranchHead::Detached);
    let tip = context.tip.unwrap_or_else(|| panic!("no tip"));
    assert_eq!(tip.subject, "detached tip");
    assert!(!tip.published);
}

#[test]
fn published_tip_is_on_the_upstream() {
    let fixture = Fixture::new();
    fixture.identify();
    let remote = fixture.dir.join("remote.git");
    let output = Command::new("git")
        .args(["init", "--bare", "--template=", "-b", "main"])
        .arg(&remote)
        .output()
        .unwrap_or_else(|error| panic!("init remote: {error}"));
    assert!(output.status.success());
    fixture.git(&["commit", "--allow-empty", "-m", "base"]);
    fixture.git(&["remote", "add", "origin", "../remote.git"]);
    fixture.git(&["push", "-u", "origin", "main"]);
    let published = |fixture: &Fixture| {
        fixture
            .context()
            .unwrap_or_else(|error| panic!("context: {error}"))
            .tip
            .map(|tip| tip.published)
    };
    assert_eq!(published(&fixture), Some(true));
    fixture.git(&["commit", "--allow-empty", "-m", "ahead"]);
    assert_eq!(published(&fixture), Some(false));
}

#[test]
fn an_unset_identity_is_reported_without_hiding_the_rest_of_the_context() {
    let fixture = Fixture::new();
    fixture.write("staged.txt", "staged\n");
    fixture.git(&["add", "staged.txt"]);
    fixture.git(&["commit", "-m", "base"]);
    fixture.write("next.txt", "next\n");
    fixture.git(&["add", "next.txt"]);
    fixture.git(&["config", "commit.gpgsign", "true"]);

    let context = fixture
        .context()
        .unwrap_or_else(|error| panic!("context: {error}"));
    assert_eq!(context.staged.counts.added, 1);
    assert_eq!(context.tip.map(|tip| tip.subject), Some("base".into()));
    assert!(context.signing.gpgsign);
    let unset = IdentityUnset {
        missing_name: true,
        missing_email: true,
    };
    assert_eq!(context.identity, Err(unset));
    let error = CoreError::from(unset);
    assert_eq!(error.code(), "identity_unset");
    assert_eq!(error.to_string(), unset.to_string());
    let message = unset.to_string();
    assert!(
        message.contains("git config --global user.name"),
        "{message}"
    );
    assert!(
        message.contains("git config --global user.email"),
        "{message}"
    );

    fixture.git(&["config", "user.name", "Example User"]);
    let unset = IdentityUnset {
        missing_name: false,
        missing_email: true,
    };
    assert_eq!(fixture.context().map(|c| c.identity), Ok(Err(unset)));
    let message = unset.to_string();
    assert!(!message.contains("user.name"), "{message}");
    assert!(
        message.contains("git config --global user.email"),
        "{message}"
    );
}

#[test]
fn a_path_that_is_not_a_worktree_of_the_repository_is_refused() {
    let fixture = Fixture::new();
    fixture.identify();
    let repo = fixture.open();
    let elsewhere = GitPath::from(fixture.dir.to_string_lossy().as_bytes().to_vec());
    assert_eq!(
        fixture.service.commit_context(&repo, &elsewhere).err(),
        Some(CoreError::PathOutsideRepository)
    );
}
