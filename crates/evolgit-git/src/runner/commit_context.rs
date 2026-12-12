//! Read-only inputs of the commit editor: the tip commit, whether the tip is
//! published, Git's effective identity and the effective signing configuration.
//!
//! Every call goes through [`GitRunner`]'s read-only command, in the
//! repository's own environment, so repository, global and system
//! configuration apply exactly as they do for `git commit`.

use super::{GitError, GitRunner};
use std::path::Path;

/// The commit HEAD points to, as the amend card shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TipCommit {
    pub sha: String,
    /// Git's subject line (`%s`): the first paragraph on one line.
    pub subject: String,
    /// The message after the subject (`%b`), without trailing line endings.
    pub body: String,
    /// The tip is reachable from the branch's upstream. A detached HEAD, a
    /// branch with no upstream and an upstream whose ref is gone are not published.
    pub published: bool,
}

/// `user.name` and `user.email` as `git commit` would see them; `None` when
/// unset or blank, since Git refuses an empty name or email.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitIdentity {
    pub name: Option<String>,
    pub email: Option<String>,
}

/// The name and email of an identity line (`Name <email> time zone`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ident {
    pub name: String,
    pub email: String,
}

/// Signing configuration. The key itself is never read into this type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SigningConfig {
    /// `commit.gpgsign`.
    pub gpgsign: bool,
    /// `gpg.format`, `openpgp` when unset.
    pub format: GpgFormat,
    /// `user.signingkey` is set and not blank.
    pub has_signing_key: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GpgFormat {
    OpenPgp,
    X509,
    Ssh,
    /// A value this build does not know; Git decides whether it is valid.
    Other(String),
}

impl GitRunner {
    /// The tip of HEAD, or `None` on an unborn branch.
    pub fn tip_commit(&self, repo_dir: impl AsRef<Path>) -> Result<Option<TipCommit>, GitError> {
        let dir = repo_dir.as_ref();
        match self.execute(dir, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]) {
            Ok(_) => {}
            Err(GitError::CommandFailed { code: Some(1), .. }) => return Ok(None),
            Err(error) => return Err(error),
        }
        let output = self.execute(
            dir,
            &[
                "log",
                "-1",
                "--no-show-signature",
                "--format=%H%x00%s%x00%b",
                "HEAD",
                "--",
            ],
        )?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut parts = text.splitn(3, '\0');
        let mut next = || parts.next().unwrap_or_default();
        let sha = next().to_owned();
        let subject = next().to_owned();
        let body = next().trim_end_matches(['\r', '\n']).to_owned();
        Ok(Some(TipCommit {
            sha,
            subject,
            body,
            published: self.tip_is_on_upstream(dir)?,
        }))
    }

    fn tip_is_on_upstream(&self, dir: &Path) -> Result<bool, GitError> {
        match self.execute(dir, &["merge-base", "--is-ancestor", "HEAD", "@{upstream}"]) {
            Ok(_) => Ok(true),
            // 1: not an ancestor. 128: no upstream (detached HEAD, none set, ref gone).
            Err(GitError::CommandFailed {
                code: Some(1 | 128),
                ..
            }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Git's configured `user.name` and `user.email`.
    pub fn identity(&self, repo_dir: impl AsRef<Path>) -> Result<GitIdentity, GitError> {
        let dir = repo_dir.as_ref();
        Ok(GitIdentity {
            name: self.config_text(dir, "user.name")?,
            email: self.config_text(dir, "user.email")?,
        })
    }

    /// The author Git would record, from `git var GIT_AUTHOR_IDENT`: it honours
    /// `author.*`, `user.*` and the `GIT_AUTHOR_*` / `GIT_COMMITTER_*`
    /// variables. `None` when Git cannot determine the author or the
    /// committer (a non-zero exit). Git is not allowed to guess an identity from
    /// the machine (`user.useConfigOnly`): that would be a silent default (D9).
    pub fn effective_identity(
        &self,
        repo_dir: impl AsRef<Path>,
    ) -> Result<Option<Ident>, GitError> {
        let dir = repo_dir.as_ref();
        let ident =
            |name: &str| match self.execute(dir, &["-c", "user.useConfigOnly=true", "var", name]) {
                Ok(output) => Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned())),
                Err(GitError::CommandFailed { .. }) => Ok(None),
                Err(error) => Err(error),
            };
        let author = ident("GIT_AUTHOR_IDENT")?;
        let committer = ident("GIT_COMMITTER_IDENT")?;
        Ok(match (author, committer) {
            (Some(author), Some(_)) => parse_ident(&author),
            _ => None,
        })
    }

    /// `commit.gpgsign`, `gpg.format` and whether `user.signingkey` is set.
    pub fn signing_config(&self, repo_dir: impl AsRef<Path>) -> Result<SigningConfig, GitError> {
        let dir = repo_dir.as_ref();
        let gpgsign = self.execute_config(dir, &["--type=bool", "commit.gpgsign"])?;
        Ok(SigningConfig {
            gpgsign: gpgsign.as_deref() == Some("true"),
            format: match self.config_text(dir, "gpg.format")?.as_deref() {
                None | Some("openpgp") => GpgFormat::OpenPgp,
                Some("x509") => GpgFormat::X509,
                Some("ssh") => GpgFormat::Ssh,
                Some(other) => GpgFormat::Other(other.to_owned()),
            },
            has_signing_key: self.config_text(dir, "user.signingkey")?.is_some(),
        })
    }

    /// A configured value with surrounding whitespace removed; `None` when unset or blank.
    fn config_text(&self, dir: &Path, key: &str) -> Result<Option<String>, GitError> {
        Ok(self
            .execute_config(dir, &[key])?
            .filter(|value| !value.is_empty()))
    }

    /// `git config --get <args>`; exit code 1 means the key is unset.
    fn execute_config(&self, dir: &Path, args: &[&str]) -> Result<Option<String>, GitError> {
        let mut full = vec!["config", "--get"];
        full.extend_from_slice(args);
        match self.execute(dir, &full) {
            Ok(output) => Ok(Some(
                String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            )),
            Err(GitError::CommandFailed { code: Some(1), .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// `Name <email> 1700000000 +0100`: the name is everything before the last ` <`.
fn parse_ident(line: &str) -> Option<Ident> {
    let line = line.trim_end();
    let (name, rest) = line.rsplit_once('<')?;
    let (email, _time_zone) = rest.split_once('>')?;
    Some(Ident {
        name: name.trim_end().to_owned(),
        email: email.to_owned(),
    })
}
