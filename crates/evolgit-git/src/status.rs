//! Parses `git status --porcelain=v2 -z --branch`, never human-readable output.
//!
//! Branch headers and entries (`1`, `2`, `u`, `?`, `!`) end in NUL. A `2`
//! entry is followed by a second NUL-terminated field for the original path.
//! Paths are kept byte-for-byte; branch and future header text is decoded lossily.

pub use crate::path::GitPath;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StatusReport {
    pub branch: BranchInfo,
    pub entries: Vec<StatusEntry>,
    /// Unrecognized header lines, including their `# ` prefix, in input order.
    pub unknown_headers: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BranchInfo {
    pub oid: Option<String>,
    pub head: BranchHead,
    pub upstream: Option<String>,
    pub ahead_behind: Option<AheadBehind>,
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub enum BranchHead {
    Named(String),
    Detached,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AheadBehind {
    pub ahead: u32,
    pub behind: u32,
}

/// Tracked modes are octal: HEAD, index, worktree; for conflicts: stages 1–3, worktree.
/// Object IDs follow the same order, omitting the worktree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatusEntry {
    Ordinary {
        xy: Xy,
        submodule: Submodule,
        modes: [u32; 3],
        oids: [String; 2],
        path: GitPath,
    },
    Renamed {
        xy: Xy,
        submodule: Submodule,
        modes: [u32; 3],
        oids: [String; 2],
        kind: RenameKind,
        score: u8,
        path: GitPath,
        original_path: GitPath,
    },
    Unmerged {
        xy: Xy,
        submodule: Submodule,
        modes: [u32; 4],
        oids: [String; 3],
        kind: ConflictKind,
        path: GitPath,
    },
    Untracked {
        path: GitPath,
    },
    Ignored {
        path: GitPath,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenameKind {
    Renamed,
    Copied,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Submodule {
    None,
    State {
        commit_changed: bool,
        tracked_changes: bool,
        untracked_changes: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Xy {
    pub index: ChangeKind,
    pub worktree: ChangeKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Unmodified,
    Modified,
    TypeChanged,
    Added,
    Deleted,
    Renamed,
    Copied,
    UpdatedUnmerged,
}

/// Indices are zero-based, counting headers and entries, not rename source paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatusParseError {
    MalformedEntry { index: usize, reason: &'static str },
    TruncatedRename { index: usize },
    UnknownEntryKind { index: usize, kind: u8 },
    InvalidNumber { index: usize, field: &'static str },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StatusGroups {
    pub staged: Vec<FileChange>,
    pub unstaged: Vec<FileChange>,
    pub untracked: Vec<GitPath>,
    pub conflicted: Vec<Conflict>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileChange {
    pub kind: ChangeKind,
    pub path: GitPath,
    pub original_path: Option<GitPath>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conflict {
    pub kind: ConflictKind,
    pub path: GitPath,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConflictKind {
    BothDeleted,
    AddedByUs,
    DeletedByThem,
    AddedByThem,
    DeletedByUs,
    BothAdded,
    BothModified,
}

use StatusParseError::{InvalidNumber, MalformedEntry, TruncatedRename, UnknownEntryKind};

/// Parses a complete porcelain listing, regardless of the untracked-files mode used.
pub fn parse_status(bytes: &[u8]) -> Result<StatusReport, StatusParseError> {
    let mut report = StatusReport::default();
    let mut records = bytes.split_inclusive(|&byte| byte == 0);
    for index in 0.. {
        let Some(record) = records.next() else { break };
        let line = record
            .strip_suffix(b"\0")
            .ok_or(malformed(index, "missing NUL"))?;
        let [kind, b' ', rest @ ..] = line else {
            return Err(malformed(index, "missing entry prefix"));
        };
        let entry = match *kind {
            b'#' => {
                parse_header(&mut report, line, index)?;
                continue;
            }
            b'1' | b'2' => {
                let [xy, sub, mh, mi, mw, hh, hi, tail] = fields(rest, index)?;
                let xy = parse_xy(xy, index)?;
                let submodule = parse_submodule(sub, index)?;
                let modes = modes([mh, mi, mw], index)?;
                let oids = [hh, hi].map(text);
                if *kind == b'1' {
                    StatusEntry::Ordinary {
                        xy,
                        submodule,
                        modes,
                        oids,
                        path: git_path(tail),
                    }
                } else {
                    let [score, path] = fields(tail, index)?;
                    let (kind, score) = match score {
                        [b'R', score @ ..] => (RenameKind::Renamed, score),
                        [b'C', score @ ..] => (RenameKind::Copied, score),
                        _ => return Err(malformed(index, "invalid rename kind")),
                    };
                    let score = number(score, 10, index, "score")?;
                    if score > 100 {
                        return Err(InvalidNumber {
                            index,
                            field: "score",
                        });
                    }
                    let source = records
                        .next()
                        .and_then(|path| path.strip_suffix(b"\0"))
                        .filter(|path| !path.is_empty())
                        .ok_or(TruncatedRename { index })?;
                    StatusEntry::Renamed {
                        xy,
                        submodule,
                        modes,
                        oids,
                        kind,
                        score: score as u8,
                        path: git_path(path),
                        original_path: git_path(source),
                    }
                }
            }
            b'u' => {
                let [xy, sub, m1, m2, m3, mw, h1, h2, h3, path] = fields(rest, index)?;
                StatusEntry::Unmerged {
                    kind: conflict_kind(xy, index)?,
                    xy: parse_xy(xy, index)?,
                    submodule: parse_submodule(sub, index)?,
                    modes: modes([m1, m2, m3, mw], index)?,
                    oids: [h1, h2, h3].map(text),
                    path: git_path(path),
                }
            }
            b'?' | b'!' => {
                let [path] = fields(rest, index)?;
                let path = git_path(path);
                if *kind == b'?' {
                    StatusEntry::Untracked { path }
                } else {
                    StatusEntry::Ignored { path }
                }
            }
            kind => return Err(UnknownEntryKind { index, kind }),
        };
        report.entries.push(entry);
    }
    Ok(report)
}

fn malformed(index: usize, reason: &'static str) -> StatusParseError {
    MalformedEntry { index, reason }
}

fn parse_header(
    report: &mut StatusReport,
    line: &[u8],
    index: usize,
) -> Result<(), StatusParseError> {
    let mut parts = line[2..].splitn(2, |&byte| byte == b' ');
    let name = parts.next().unwrap_or_default();
    let value = parts.next().filter(|part| !part.is_empty());
    match (name, value) {
        (b"branch.oid", Some(value)) => {
            report.branch.oid = (value != b"(initial)").then(|| text(value))
        }
        (b"branch.head", Some(b"(detached)")) => report.branch.head = BranchHead::Detached,
        (b"branch.head", Some(value)) => report.branch.head = BranchHead::Named(text(value)),
        (b"branch.upstream", Some(value)) => report.branch.upstream = Some(text(value)),
        (b"branch.ab", Some(value)) => {
            let [ahead, behind] = fields(value, index)?;
            let count = |raw: &[u8], sign, field| {
                number(
                    raw.strip_prefix(&[sign]).unwrap_or_default(),
                    10,
                    index,
                    field,
                )
            };
            report.branch.ahead_behind = Some(AheadBehind {
                ahead: count(ahead, b'+', "ahead")?,
                behind: count(behind, b'-', "behind")?,
            });
        }
        (b"branch.oid" | b"branch.head" | b"branch.upstream" | b"branch.ab", None) => {
            return Err(malformed(index, "missing header value"));
        }
        _ => report.unknown_headers.push(text(line)),
    }
    Ok(())
}

// Only split the fixed metadata fields: the last field may begin with or contain spaces.
fn fields<const N: usize>(bytes: &[u8], index: usize) -> Result<[&[u8]; N], StatusParseError> {
    let mut parts = bytes.splitn(N, |&byte| byte == b' ');
    let mut fields = [b"".as_slice(); N];
    for field in &mut fields {
        *field = parts
            .next()
            .filter(|part| !part.is_empty())
            .ok_or(malformed(index, "missing field"))?;
    }
    Ok(fields)
}

fn modes<const N: usize>(raw: [&[u8]; N], index: usize) -> Result<[u32; N], StatusParseError> {
    let mut modes = [0; N];
    for (mode, bytes) in modes.iter_mut().zip(raw) {
        *mode = number(bytes, 8, index, "mode")?;
    }
    Ok(modes)
}

fn number(
    bytes: &[u8],
    radix: u32,
    index: usize,
    field: &'static str,
) -> Result<u32, StatusParseError> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| u32::from_str_radix(s, radix).ok())
        .ok_or(InvalidNumber { index, field })
}

fn parse_xy(bytes: &[u8], index: usize) -> Result<Xy, StatusParseError> {
    use ChangeKind::*;
    let invalid = || malformed(index, "invalid XY");
    let change = |byte| {
        Ok(match byte {
            b'.' => Unmodified,
            b'M' => Modified,
            b'T' => TypeChanged,
            b'A' => Added,
            b'D' => Deleted,
            b'R' => Renamed,
            b'C' => Copied,
            b'U' => UpdatedUnmerged,
            _ => return Err(invalid()),
        })
    };
    let &[x, y] = bytes else {
        return Err(invalid());
    };
    Ok(Xy {
        index: change(x)?,
        worktree: change(y)?,
    })
}

fn parse_submodule(bytes: &[u8], index: usize) -> Result<Submodule, StatusParseError> {
    match bytes {
        b"N..." => Ok(Submodule::None),
        &[b'S', c @ (b'C' | b'.'), m @ (b'M' | b'.'), u @ (b'U' | b'.')] => Ok(Submodule::State {
            commit_changed: c == b'C',
            tracked_changes: m == b'M',
            untracked_changes: u == b'U',
        }),
        _ => Err(malformed(index, "invalid submodule state")),
    }
}

fn conflict_kind(bytes: &[u8], index: usize) -> Result<ConflictKind, StatusParseError> {
    use ConflictKind::*;
    Ok(match bytes {
        b"DD" => BothDeleted,
        b"AU" => AddedByUs,
        b"UD" => DeletedByThem,
        b"UA" => AddedByThem,
        b"DU" => DeletedByUs,
        b"AA" => BothAdded,
        b"UU" => BothModified,
        _ => return Err(malformed(index, "invalid conflict XY")),
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn git_path(bytes: &[u8]) -> GitPath {
    GitPath::from(bytes.to_vec())
}

impl StatusReport {
    /// A tracked path can appear in both groups; unmerged entries only appear as conflicts.
    pub fn groups(&self) -> StatusGroups {
        let mut groups = StatusGroups::default();
        for entry in &self.entries {
            let (xy, path, original_path) = match entry {
                StatusEntry::Ordinary { xy, path, .. } => (xy, path, None),
                StatusEntry::Renamed {
                    xy,
                    path,
                    original_path,
                    ..
                } => (xy, path, Some(original_path)),
                StatusEntry::Unmerged { kind, path, .. } => {
                    groups.conflicted.push(Conflict {
                        kind: *kind,
                        path: path.clone(),
                    });
                    continue;
                }
                StatusEntry::Untracked { path } => {
                    groups.untracked.push(path.clone());
                    continue;
                }
                StatusEntry::Ignored { .. } => continue,
            };
            for (kind, group) in [
                (xy.index, &mut groups.staged),
                (xy.worktree, &mut groups.unstaged),
            ] {
                if kind != ChangeKind::Unmodified {
                    group.push(FileChange {
                        kind,
                        path: path.clone(),
                        original_path: original_path.cloned(),
                    });
                }
            }
        }
        groups
    }
}
