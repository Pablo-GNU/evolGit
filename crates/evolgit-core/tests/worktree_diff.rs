#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use common::{git, linked, TempDir};
use evolgit_core::{CoreError, DiffContent, DiffSide, DiffUnavailable, RepositoryService};
use evolgit_git::path::GitPath;

#[test]
fn reads_each_side_of_a_partially_staged_rename_in_the_selected_worktree() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    git(&topic, &["mv", "tracked.txt", "renamed [1].txt"]);
    fs::write(topic.join("renamed [1].txt"), b"worktree\n").unwrap();
    fs::write(topic.join("new.txt"), b"new\r\nno final newline").unwrap();
    fs::write(main.join("tracked.txt"), b"main\n").unwrap();

    let index = topic.join(git_dir(&topic)).join("index");
    let index_bytes = fs::read(&index).unwrap();
    let index_modified = fs::metadata(&index).unwrap().modified().unwrap();
    let main_index = main.join(".git/index");
    let main_index_bytes = fs::read(&main_index).unwrap();
    let lock = index.with_file_name("index.lock");
    fs::write(&lock, b"other Git operation").unwrap();

    let service = RepositoryService::new();
    let repo = service.open_repository(main.to_str().unwrap()).unwrap();
    let status_path = service
        .list_worktrees(&repo)
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_selected_root)
        .unwrap()
        .worktree
        .path;
    let status = service.worktree_status(&repo, &status_path).unwrap();
    let name = &status.groups.staged[0].path;
    assert_eq!(name.as_bytes(), b"renamed [1].txt");
    let read = |side, path: &GitPath| service.worktree_diff(&repo, &status_path, side, path);
    let staged = read(DiffSide::Staged, name).unwrap();
    assert_eq!(staged.path, *name);
    assert_eq!(staged.side, DiffSide::Staged);
    assert_eq!(staged.original_path.unwrap().as_bytes(), b"tracked.txt");
    let DiffContent::Patch { header, hunks } = staged.content else {
        panic!("expected a rename patch: {:?}", staged.content);
    };
    assert!(
        header.ends_with("rename from tracked.txt\nrename to renamed [1].txt\n"),
        "{header}"
    );
    assert!(hunks.is_empty());

    let unstaged = read(DiffSide::Unstaged, &status.groups.unstaged[0].path).unwrap();
    assert_eq!(unstaged.side, DiffSide::Unstaged);
    assert_eq!(unstaged.path, *name);
    assert_eq!(unstaged.original_path, None);
    let DiffContent::Patch { hunks, .. } = unstaged.content else {
        panic!("expected an unstaged patch: {:?}", unstaged.content);
    };
    assert_eq!(hunks.len(), 1);
    assert_eq!(
        (
            hunks[0].old_start,
            hunks[0].old_lines,
            hunks[0].new_start,
            hunks[0].new_lines
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(hunks[0].text, "@@ -1 +1 @@\n-base\n+worktree\n");

    let untracked = read(DiffSide::Untracked, &status.groups.untracked[0]).unwrap();
    assert_eq!(untracked.path.as_bytes(), b"new.txt");
    assert_eq!(untracked.side, DiffSide::Untracked);
    assert_eq!(untracked.original_path, None);
    assert_eq!(
        untracked.content,
        DiffContent::Untracked {
            text: "new\r\nno final newline".into()
        }
    );
    for (side, path) in [
        (DiffSide::Staged, "new.txt"),
        (DiffSide::Untracked, "../main repo/tracked.txt"),
    ] {
        assert_eq!(
            read(side, &GitPath::from(path)),
            Err(CoreError::InvalidPath {
                reason: "Path is not a change on the requested side of this worktree".into()
            })
        );
    }
    assert_eq!(
        service.worktree_diff(&repo, &repo.root, DiffSide::Staged, name),
        Err(CoreError::InvalidPath {
            reason: "Path is not a change on the requested side of this worktree".into()
        })
    );
    assert_eq!(fs::read(&index).unwrap(), index_bytes);
    assert_eq!(
        fs::metadata(index).unwrap().modified().unwrap(),
        index_modified
    );
    assert_eq!(fs::read(main_index).unwrap(), main_index_bytes);
    assert_eq!(fs::read(lock).unwrap(), b"other Git operation");
    assert_eq!(
        fs::read(topic.join("renamed [1].txt")).unwrap(),
        b"worktree\n"
    );
    assert!(!topic.join("tracked.txt").exists());
    assert_eq!(
        fs::read(topic.join("new.txt")).unwrap(),
        b"new\r\nno final newline"
    );
    assert_eq!(fs::read(main.join("tracked.txt")).unwrap(), b"main\n");
}

fn git_dir(worktree: &std::path::Path) -> std::path::PathBuf {
    let output = git(worktree, &["rev-parse", "--absolute-git-dir"]);
    String::from_utf8(output).unwrap().trim_end().into()
}

#[test]
fn staged_and_unstaged_patches_use_their_own_baselines_and_keep_exact_hunks() {
    let temp = TempDir::new();
    let path = temp.committed_repo();
    fs::write(path.join("tracked.txt"), b"staged").unwrap();
    git(&path, &["add", "tracked.txt"]);
    fs::write(path.join("tracked.txt"), b"unstaged\n").unwrap();
    let service = RepositoryService::new();
    let repo = service.open_repository(path.to_str().unwrap()).unwrap();
    let name = GitPath::from("tracked.txt");
    let patch = |side, expected_hunk, expected_line| {
        let diff = service
            .worktree_diff(&repo, &repo.root, side, &name)
            .unwrap();
        let DiffContent::Patch { header, hunks } = diff.content else {
            panic!("expected patch, got {:?}", diff.content);
        };
        assert!(header.ends_with("--- a/tracked.txt\n+++ b/tracked.txt\n"));
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].text, expected_hunk);
        assert_eq!(hunks[0].old_start, expected_line);
    };
    patch(
        DiffSide::Staged,
        "@@ -1 +1 @@\n-base\n+staged\n\\ No newline at end of file\n",
        1,
    );
    patch(
        DiffSide::Unstaged,
        "@@ -1 +1 @@\n-staged\n\\ No newline at end of file\n+unstaged\n",
        1,
    );
}

#[cfg(unix)]
#[test]
fn patch_read_and_exact_side_review_do_not_spawn_hash_object() {
    use common::write_executable;
    use evolgit_git::GitRunner;

    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let wrapper = temp.path().join("git-without-hash-object");
    write_executable(
        &wrapper,
        "case \" $* \" in *' hash-object '*) printf '%s\\n' 'hash-object unavailable' >&2; exit 1;; esac\nexec git \"$@\"",
    );
    let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper));
    let repo = service.open_repository(dir.to_str().unwrap()).unwrap();
    let name = GitPath::from("tracked.txt");
    let file = dir.join("tracked.txt");
    let index = dir.join(".git/index");
    fs::write(&file, b"dirty\n").unwrap();
    let read = |side| {
        let before = fs::read(&index).unwrap();
        let diff = service
            .worktree_diff(&repo, &repo.root, side, &name)
            .unwrap();
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(fs::read(&file).unwrap(), b"dirty\n");
        assert!(diff.hunk_review.is_some());
        assert_eq!(diff.path, name);
        assert_eq!(diff.side, side);
        diff
    };
    let unstaged = read(DiffSide::Unstaged);
    let DiffContent::Patch { header, hunks } = &unstaged.content else {
        panic!("expected an exact patch, got {:?}", unstaged.content);
    };
    assert!(header.ends_with("\n--- a/tracked.txt\n+++ b/tracked.txt\n"));
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].text, "@@ -1 +1 @@\n-base\n+dirty\n");
    assert_eq!(read(DiffSide::Unstaged), unstaged);

    git(&dir, &["add", "tracked.txt"]);
    let staged = read(DiffSide::Staged);
    assert_eq!(staged.content, unstaged.content);
    assert_ne!(staged.hunk_review, unstaged.hunk_review);
}

#[test]
fn separated_hunks_keep_exact_ranges_and_text_even_with_inter_hunk_context_configured() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let base: String = (1..=24).map(|n| format!("[{n:02}]\n")).collect();
    let edited = base
        .replace("[02]\n", "[02]\ninserted\n")
        .replace("[18]", "changed");
    let file = dir.join("tracked.txt");
    fs::write(&file, base).unwrap();
    git(&dir, &["commit", "-am", "multi-hunk base"]);
    git(&dir, &["config", "diff.interHunkContext", "100"]);
    fs::write(&file, edited).unwrap();
    let service = RepositoryService::new();
    let repo = service.open_repository(dir.to_str().unwrap()).unwrap();
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Unstaged,
            &GitPath::from("tracked.txt"),
        )
        .unwrap();
    let DiffContent::Patch { header, hunks } = diff.content else {
        panic!("expected text patch: {:?}", diff.content);
    };
    assert!(header.starts_with("diff --git a/tracked.txt b/tracked.txt\nindex "));
    assert!(header.ends_with("\n--- a/tracked.txt\n+++ b/tracked.txt\n"));
    assert!(!header.contains("@@"));
    assert_eq!(hunks.len(), 2);
    let ranges = |h: &evolgit_core::PatchHunk| (h.old_start, h.old_lines, h.new_start, h.new_lines);
    assert_eq!(ranges(&hunks[0]), (1, 5, 1, 6));
    assert_eq!(ranges(&hunks[1]), (15, 7, 16, 7));
    assert_eq!(
        hunks[0].text,
        "@@ -1,5 +1,6 @@\n [01]\n [02]\n+inserted\n [03]\n [04]\n [05]\n"
    );
    assert_eq!(
        hunks[1].text,
        "@@ -15,7 +16,7 @@\n [15]\n [16]\n [17]\n-[18]\n+changed\n [19]\n [20]\n [21]\n"
    );
}

#[test]
fn staged_copy_keeps_its_original_path_and_copy_header() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    git(&dir, &["config", "status.renames", "copies"]);
    let base: String = (1..=20).map(|n| format!("[line {n:02}]\n")).collect();
    fs::write(dir.join("tracked.txt"), &base).unwrap();
    git(&dir, &["commit", "-am", "copy base"]);
    fs::write(
        dir.join("new copy.txt"),
        base.replace("[line 12]", "[replaced]"),
    )
    .unwrap();
    fs::write(
        dir.join("tracked.txt"),
        base.replace("[line 02]", "[source changed]"),
    )
    .unwrap();
    git(&dir, &["add", "-A"]);
    let service = RepositoryService::new();
    let repo = service.open_repository(dir.to_str().unwrap()).unwrap();
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Staged,
            &GitPath::from("new copy.txt"),
        )
        .unwrap();
    assert_eq!(diff.original_path, Some(GitPath::from("tracked.txt")));
    let DiffContent::Patch { header, hunks } = diff.content else {
        panic!("expected copy patch: {:?}", diff.content);
    };
    assert!(
        header.contains("\ncopy from tracked.txt\ncopy to new copy.txt\n"),
        "{header}"
    );
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].text, "@@ -9,7 +9,7 @@\n [line 09]\n [line 10]\n [line 11]\n-[line 12]\n+[replaced]\n [line 13]\n [line 14]\n [line 15]\n");
}

#[cfg(unix)]
#[test]
fn type_change_with_two_file_patches_is_unsupported() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let file = dir.join("tracked.txt");
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink("target", &file).unwrap();
    git(&dir, &["add", "tracked.txt"]);
    let patch = git(
        &dir,
        &[
            "diff",
            "--cached",
            "--patch",
            "--no-renames",
            "--",
            "tracked.txt",
        ],
    );
    assert_eq!(
        patch
            .split(|&byte| byte == b'\n')
            .filter(|line| line.starts_with(b"diff --git "))
            .count(),
        2
    );
    let service = RepositoryService::new();
    let repo = service.open_repository(dir.to_str().unwrap()).unwrap();
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Staged,
            &GitPath::from("tracked.txt"),
        )
        .unwrap();
    assert_eq!(
        diff.content,
        DiffContent::Unavailable {
            reason: DiffUnavailable::Unsupported
        }
    );
    assert_eq!(diff.original_path, None);
}

#[test]
fn reports_unavailable_content_without_hunks() {
    let temp = TempDir::new();
    let path = temp.committed_repo();
    let huge = vec![b'x'; 1024 * 1024 + 1];
    for (name, bytes) in [
        ("binary", &b"blob\0bytes"[..]),
        ("not-utf8", &b"hello \xff\n"[..]),
        ("too-large", huge.as_slice()),
        ("driver", &b"looks like text\n"[..]),
        ("empty", &b""[..]),
    ] {
        fs::write(path.join(format!("staged-{name}")), bytes).unwrap();
        fs::write(path.join(name), bytes).unwrap();
    }
    fs::write(path.join(".gitattributes"), b"staged-driver -diff\n").unwrap();
    git(
        &path,
        &[
            "add",
            "staged-binary",
            "staged-not-utf8",
            "staged-too-large",
            "staged-driver",
            "staged-empty",
        ],
    );
    let service = RepositoryService::new();
    let repo = service.open_repository(path.to_str().unwrap()).unwrap();
    for (name, reason) in [
        ("binary", DiffUnavailable::Binary),
        ("not-utf8", DiffUnavailable::NonUtf8),
        ("too-large", DiffUnavailable::TooLarge),
    ] {
        for (side, name) in [
            (DiffSide::Staged, format!("staged-{name}")),
            (DiffSide::Untracked, name.into()),
        ] {
            let diff = service
                .worktree_diff(&repo, &repo.root, side, &GitPath::from(name.as_str()))
                .unwrap();
            assert_eq!(diff.content, DiffContent::Unavailable { reason });
        }
    }
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Staged,
            &GitPath::from("staged-driver"),
        )
        .unwrap();
    assert_eq!(
        diff.content,
        DiffContent::Unavailable {
            reason: DiffUnavailable::Binary
        }
    );
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Untracked,
            &GitPath::from("empty"),
        )
        .unwrap();
    assert_eq!(
        diff.content,
        DiffContent::Untracked {
            text: String::new()
        }
    );
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Staged,
            &GitPath::from("staged-empty"),
        )
        .unwrap();
    assert!(matches!(diff.content, DiffContent::Patch { hunks, .. } if hunks.is_empty()));
}

#[cfg(unix)]
#[test]
fn uses_raw_literal_paths_and_does_not_read_an_untracked_symlink_target() {
    use std::{
        ffi::OsStr,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };

    let temp = TempDir::new();
    let path = temp.committed_repo();
    // Distinct names with the same lossy display, plus pathspec-magic syntax.
    let raw = b":(glob)x-\xff[1]";
    let other = ":(glob)x-\u{fffd}[1]";
    fs::write(path.join(OsStr::from_bytes(raw)), b"raw\n").unwrap();
    fs::write(path.join(other), b"other\n").unwrap();
    git(&path, &["add", "-A"]);
    fs::write(path.join(OsStr::from_bytes(raw)), b"raw unstaged\n").unwrap();
    let outside = temp.path().join("outside.txt");
    fs::write(&outside, b"outside\n").unwrap();
    symlink(&outside, path.join("link")).unwrap();
    let service = RepositoryService::new();
    let repo = service.open_repository(path.to_str().unwrap()).unwrap();
    let raw_path = GitPath::from(raw.to_vec());
    for (side, body) in [
        (DiffSide::Staged, "+raw\n"),
        (DiffSide::Unstaged, "+raw unstaged\n"),
    ] {
        let diff = service
            .worktree_diff(&repo, &repo.root, side, &raw_path)
            .unwrap();
        assert_eq!(diff.path.as_bytes(), raw);
        assert!(
            matches!(diff.content, DiffContent::Patch { hunks, .. } if hunks.len() == 1 && hunks[0].text.ends_with(body))
        );
    }
    let diff = service
        .worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Untracked,
            &GitPath::from("link"),
        )
        .unwrap();
    assert_eq!(
        diff.content,
        DiffContent::Unavailable {
            reason: DiffUnavailable::Unsupported
        }
    );
    assert_eq!(fs::read(outside).unwrap(), b"outside\n");
}
