//! What the commit editor reads before it opens: the staged set, the tip
//! (for the amend card), Git's identity and the signing configuration.

use std::fmt;

use crate::{write_guard::WriteSnapshot, CoreError};
use evolgit_git::{
    runner::{SigningConfig, TipCommit},
    status::{BranchInfo, ChangeKind, FileChange},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitContext {
    /// HEAD, as `status` reports it: a branch, a detached HEAD, or an unborn branch (no oid).
    pub branch: BranchInfo,
    pub staged: StagedSummary,
    /// The commit an amend would replace; `None` on an unborn branch.
    pub tip: Option<TipCommit>,
    /// Git's identity, or why there is none: the editor still shows the rest,
    /// explains the problem and disables Commit.
    pub identity: Result<AuthorIdentity, IdentityUnset>,
    pub signing: SigningConfig,
    /// HEAD and the staged set read together with `staged`; a commit is
    /// refused if they differ when it runs.
    pub snapshot: WriteSnapshot,
}

/// Git's effective `user.name` and `user.email`, both set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorIdentity {
    pub name: String,
    pub email: String,
}

/// Git has no usable `user.name` and/or `user.email` in the repository's
/// environment. Converts into [`CoreError::IdentityUnset`] (`identity_unset`),
/// which is what a commit attempt is refused with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityUnset {
    pub missing_name: bool,
    pub missing_email: bool,
}

impl fmt::Display for IdentityUnset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let missing = match (self.missing_name, self.missing_email) {
            (true, true) => "user.name and user.email",
            (true, false) => "user.name",
            _ => "user.email",
        };
        write!(
            f,
            "Git has no {missing} configured in the repository's environment, so it cannot record an author. Configure it there, for example:"
        )?;
        if self.missing_name {
            f.write_str(" git config --global user.name \"Your Name\"")?;
        }
        if self.missing_email {
            f.write_str(" git config --global user.email \"you@example.com\"")?;
        }
        Ok(())
    }
}

impl From<IdentityUnset> for CoreError {
    fn from(unset: IdentityUnset) -> Self {
        Self::IdentityUnset {
            missing_name: unset.missing_name,
            missing_email: unset.missing_email,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedSummary {
    pub files: Vec<FileChange>,
    pub counts: StagedCounts,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StagedCounts {
    pub total: usize,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub renamed: usize,
    pub copied: usize,
    pub type_changed: usize,
}

impl StagedSummary {
    pub(crate) fn new(files: Vec<FileChange>) -> Self {
        let mut counts = StagedCounts {
            total: files.len(),
            ..StagedCounts::default()
        };
        for file in &files {
            let count = match file.kind {
                ChangeKind::Added => &mut counts.added,
                ChangeKind::Modified => &mut counts.modified,
                ChangeKind::Deleted => &mut counts.deleted,
                ChangeKind::Renamed => &mut counts.renamed,
                ChangeKind::Copied => &mut counts.copied,
                ChangeKind::TypeChanged => &mut counts.type_changed,
                ChangeKind::Unmodified | ChangeKind::UpdatedUnmerged => continue,
            };
            *count += 1;
        }
        Self { files, counts }
    }
}

#[cfg(test)]
mod tests;
