//! Git's `--progress` lines, parsed into phases (T6).
//!
//! Git prints progress on stderr, one update per line, separated by `\r` while
//! a phase advances and by `\n` when it ends; what the other side reports is
//! prefixed with `remote: ` and lines are padded with trailing spaces. Chunks
//! arrive in arbitrary pieces, so a bounded pending buffer keeps the bytes of a
//! line until its separator arrives.
//!
//! Only the English text is understood, which is why the clone forces
//! `LC_ALL=C`/`LANG=C` (see [`super::CloneRunner::command`]): a localized Git
//! prints `Recibiendo objetos`, and the raw output still reaches the caller, so
//! nothing is lost — the phase simply is not recognized.

use super::{ClonePhase, PhaseUpdate};

/// Bytes kept while a line has no separator yet. Anything longer is dropped, so
/// output that never ends a line cannot grow memory.
pub(super) const MAX_PENDING: usize = 8 * 1024;

/// The parser of one clone's stderr.
#[derive(Debug, Default)]
pub(super) struct Parser {
    pub(super) pending: Vec<u8>,
}

impl Parser {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Adds `bytes` and returns the updates its complete lines carry.
    pub(super) fn feed(&mut self, bytes: &[u8]) -> Vec<PhaseUpdate> {
        self.pending.extend_from_slice(bytes);
        let mut updates = Vec::new();
        let mut start = 0;
        for (at, byte) in self.pending.iter().enumerate() {
            if !matches!(byte, b'\r' | b'\n') {
                continue;
            }
            if let Some(update) = parse(&self.pending[start..at]) {
                updates.push(update);
            }
            start = at + 1;
        }
        self.pending.drain(..start);
        if self.pending.len() > MAX_PENDING {
            self.pending.clear();
        }
        updates
    }

    /// The last line, which a run that ended without a separator leaves.
    pub(super) fn finish(&mut self) -> Option<PhaseUpdate> {
        let update = parse(&self.pending);
        self.pending.clear();
        update
    }
}

/// One progress line, or nothing when the segment is not a phase update.
fn parse(segment: &[u8]) -> Option<PhaseUpdate> {
    let text = String::from_utf8_lossy(segment);
    let text = text.trim();
    let text = text.strip_prefix("remote: ").unwrap_or(text).trim_start();
    let (label, rest) = text.split_once(':')?;
    let phase = phase(label.trim())?;
    let rest = rest.trim_start();
    Some(PhaseUpdate {
        phase,
        percent: percent(rest)?,
        items: items(rest),
    })
}

fn phase(label: &str) -> Option<ClonePhase> {
    Some(match label {
        "Counting objects" => ClonePhase::Counting,
        "Compressing objects" => ClonePhase::Compressing,
        "Receiving objects" => ClonePhase::Receiving,
        "Resolving deltas" => ClonePhase::ResolvingDeltas,
        // Git renamed the checkout phase; both names are in the wild.
        "Checking out files" | "Updating files" => ClonePhase::UpdatingFiles,
        _ => return None,
    })
}

/// The percentage Git printed, as a whole number between 0 and 100.
fn percent(text: &str) -> Option<u8> {
    let bytes = text.as_bytes();
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits == 0 || bytes.get(digits) != Some(&b'%') {
        return None;
    }
    let value = text[..digits].parse::<u16>().ok()?;
    u8::try_from(value.min(100)).ok()
}

/// The `(done/total)` Git prints after the percentage, when it prints one.
fn items(text: &str) -> Option<(u64, u64)> {
    let inside = text.split_once('(')?.1.split_once(')')?.0;
    let (done, total) = inside.split_once('/')?;
    Some((done.trim().parse().ok()?, total.trim().parse().ok()?))
}
