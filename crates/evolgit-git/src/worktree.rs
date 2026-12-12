//! Parses the bytes of `git worktree list --porcelain -z` (Git 2.36+),
//! never the human-readable output.
//!
//! Each record starts with `worktree <path>`. Each attribute ends in a NUL,
//! and an empty attribute (a second NUL) ends the record. Paths are kept
//! byte-for-byte; other text, including reasons and future attributes, is
//! decoded as UTF-8 with replacement.

pub use crate::path::GitPath;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorktreeKind {
    Main,
    Linked,
    Bare,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lock {
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prunable {
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Worktree {
    pub path: GitPath,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub kind: WorktreeKind,
    pub detached: bool,
    pub locked: Option<Lock>,
    pub prunable: Option<Prunable>,
    pub unknown_attributes: Vec<String>,
}

/// Structural errors. Record indices are zero-based.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorktreeParseError {
    MissingPath {
        record: usize,
    },
    TruncatedRecord {
        record: usize,
    },
    DuplicateAttribute {
        record: usize,
        attribute: &'static str,
    },
    InvalidAttribute {
        record: usize,
        attribute: String,
    },
}

/// Parses a complete porcelain listing, keeping unrecognized attributes.
pub fn parse_worktree_list(mut bytes: &[u8]) -> Result<Vec<Worktree>, WorktreeParseError> {
    let mut worktrees = Vec::new();
    while !bytes.is_empty() {
        let record = worktrees.len();
        let end = bytes
            .windows(2)
            .position(|pair| pair == b"\0\0")
            .ok_or(WorktreeParseError::TruncatedRecord { record })?;
        worktrees.push(parse_record(&bytes[..end], record)?);
        bytes = &bytes[end + 2..];
    }
    Ok(worktrees)
}

fn parse_record(bytes: &[u8], record: usize) -> Result<Worktree, WorktreeParseError> {
    let mut lines = bytes.split(|&byte| byte == 0);
    let path = lines
        .next()
        .and_then(|line| line.strip_prefix(b"worktree "))
        .filter(|path| !path.is_empty())
        .ok_or(WorktreeParseError::MissingPath { record })?;
    let (mut head, mut branch, mut bare, mut detached, mut locked, mut prunable) =
        (None, None, None, None, None, None);
    let mut unknown_attributes = Vec::new();
    let duplicate = |attribute| WorktreeParseError::DuplicateAttribute { record, attribute };

    for line in lines {
        let mut parts = line.splitn(2, |&byte| byte == b' ');
        let name = parts.next().unwrap_or_default();
        let value = parts.next();
        match (name, value) {
            (b"worktree", _) => return Err(duplicate("worktree")),
            (b"HEAD", Some(value)) if !value.is_empty() => {
                set_once(&mut head, text(value), duplicate("HEAD"))?;
            }
            (b"branch", Some(value)) if !value.is_empty() => {
                set_once(&mut branch, text(value), duplicate("branch"))?;
            }
            (b"bare", None) => set_once(&mut bare, (), duplicate("bare"))?,
            (b"detached", None) => set_once(&mut detached, (), duplicate("detached"))?,
            (b"locked", reason) => {
                set_once(
                    &mut locked,
                    Lock {
                        reason: reason.map(text),
                    },
                    duplicate("locked"),
                )?;
            }
            (b"prunable", reason) => {
                set_once(
                    &mut prunable,
                    Prunable {
                        reason: reason.map(text),
                    },
                    duplicate("prunable"),
                )?;
            }
            (b"HEAD" | b"branch" | b"bare" | b"detached", _) => {
                return Err(WorktreeParseError::InvalidAttribute {
                    record,
                    attribute: text(name),
                });
            }
            _ => unknown_attributes.push(text(line)),
        }
    }

    let kind = match (record, bare) {
        (0, Some(())) => WorktreeKind::Bare,
        (0, None) => WorktreeKind::Main,
        _ => WorktreeKind::Linked,
    };
    Ok(Worktree {
        path: GitPath::from(path.to_vec()),
        head,
        branch,
        kind,
        detached: detached.is_some(),
        locked,
        prunable,
        unknown_attributes,
    })
}

fn set_once<T>(
    slot: &mut Option<T>,
    value: T,
    duplicate: WorktreeParseError,
) -> Result<(), WorktreeParseError> {
    if slot.replace(value).is_some() {
        return Err(duplicate);
    }
    Ok(())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
