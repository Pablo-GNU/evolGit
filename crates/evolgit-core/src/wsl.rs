//! Decodes and parses `wsl.exe --list --verbose` output. Pure logic: nothing
//! here spawns a process.

use std::fmt;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WslParseError {
    InvalidUtf16,
    InvalidUtf8,
    MalformedRow { line: String },
    UnsupportedVersion { line: String },
}

impl fmt::Display for WslParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf16 => f.write_str("wsl.exe output is not valid UTF-16"),
            Self::InvalidUtf8 => f.write_str("wsl.exe output is not valid UTF-8"),
            Self::MalformedRow { line } => write!(f, "Unrecognised distribution row: {line:?}"),
            Self::UnsupportedVersion { line } => {
                write!(f, "Unsupported WSL version in row: {line:?}")
            }
        }
    }
}

impl std::error::Error for WslParseError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DistributionState {
    Running,
    Stopped,
    Installing,
    Converting,
    Uninstalling,
    /// Any other word, including localised ones; see `Distribution::state_raw`.
    Other(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Distribution {
    pub name: String,
    pub state: DistributionState,
    pub state_raw: String,
    pub wsl_version: u8,
    pub is_default: bool,
}

/// Distributions that a tool creates for itself, with the tool that owns them;
/// listed only on request.
const TOOL_OWNED: [(&str, &str); 4] = [
    ("docker-desktop", "Docker Desktop"),
    ("docker-desktop-data", "Docker Desktop"),
    ("rancher-desktop", "Rancher Desktop"),
    ("rancher-desktop-data", "Rancher Desktop"),
];

/// The tool that owns the distribution called `name` (ignoring case), if a tool does.
pub fn tool_owner(name: &str) -> Option<&'static str> {
    TOOL_OWNED
        .iter()
        .find(|(owned, _)| name.eq_ignore_ascii_case(owned))
        .map(|&(_, owner)| owner)
}

impl Distribution {
    /// The tool that created and uses this distribution (Docker Desktop,
    /// Rancher Desktop), if any.
    pub fn owner(&self) -> Option<&'static str> {
        tool_owner(&self.name)
    }

    /// Created and used by another tool, not by the user: hidden from the
    /// environment list unless asked for.
    pub fn is_tool_owned(&self) -> bool {
        self.owner().is_some()
    }
}

const UTF16_SNIFF_BYTES: usize = 64;

/// Text in UTF-16LE has NUL high bytes for most characters; UTF-8 text never
/// contains NUL.
fn looks_like_utf16le(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(UTF16_SNIFF_BYTES)];
    let high_bytes = head.iter().skip(1).step_by(2);
    let (total, nul) = high_bytes.fold((0, 0), |(total, nul), &byte| {
        (total + 1, nul + usize::from(byte == 0))
    });
    total > 0 && nul * 2 >= total
}

/// Decodes by content: UTF-16LE (default for `wsl.exe`, with or without BOM)
/// or UTF-8 (`WSL_UTF8=1`).
pub fn decode_wsl_output(bytes: &[u8]) -> Result<String, WslParseError> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16le(rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return decode_utf8(rest);
    }
    if looks_like_utf16le(bytes) {
        decode_utf16le(bytes)
    } else {
        decode_utf8(bytes)
    }
}

/// Like `decode_wsl_output`, for diagnostics that may be cut anywhere (a stderr
/// tail): never fails, replaces what it cannot decode, ignores a dangling last
/// byte of UTF-16 and a first byte that is half of a UTF-16 unit.
pub fn decode_wsl_stderr(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return lossy_utf16le(rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if looks_like_utf16le(bytes) {
        return lossy_utf16le(bytes);
    }
    match bytes.get(1..) {
        Some(shifted) if looks_like_utf16le(shifted) => lossy_utf16le(shifted),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn lossy_utf16le(bytes: &[u8]) -> String {
    let (pairs, _dangling) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16_lossy(&units)
}

fn decode_utf16le(bytes: &[u8]) -> Result<String, WslParseError> {
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(WslParseError::InvalidUtf16);
    }
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16(&units).map_err(|_| WslParseError::InvalidUtf16)
}

fn decode_utf8(bytes: &[u8]) -> Result<String, WslParseError> {
    match String::from_utf8(bytes.to_vec()) {
        Ok(text) if !text.contains('\0') => Ok(text),
        _ => Err(WslParseError::InvalidUtf8),
    }
}

/// Parses by columns: the char offsets of the header's three words (in any
/// language) are the column starts. A first line without exactly three words,
/// like the "no installed distributions" message, means no table: an empty
/// list. Every non-blank line after a table header must parse.
pub fn parse_list_verbose(text: &str) -> Result<Vec<Distribution>, WslParseError> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let Some(columns) = lines.next().and_then(column_starts) else {
        return Ok(Vec::new());
    };
    lines.map(|row| parse_row(row, columns)).collect()
}

fn column_starts(header: &str) -> Option<[usize; 3]> {
    let offset = |word: &str| word.as_ptr() as usize - header.as_ptr() as usize;
    let starts: Vec<usize> = header.split_whitespace().map(offset).collect();
    let [a, b, c] = starts[..] else { return None };
    let chars = |end| header[..end].chars().count();
    Some([chars(a), chars(b), chars(c)])
}

fn parse_row(line: &str, columns: [usize; 3]) -> Result<Distribution, WslParseError> {
    let [name_at, state_at, version_at] = columns;
    let malformed = || WslParseError::MalformedRow { line: line.into() };
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= version_at {
        return Err(malformed());
    }
    let column =
        |from: usize, to: usize| chars[from..to].iter().collect::<String>().trim().to_owned();
    let is_default = match column(0, name_at).as_str() {
        "*" => true,
        "" => false,
        _ => return Err(malformed()),
    };
    let name = column(name_at, state_at);
    let state_raw = column(state_at, version_at);
    let version = column(version_at, chars.len());
    if name.is_empty() || state_raw.is_empty() {
        return Err(malformed());
    }
    let wsl_version = match version.as_str() {
        "1" => 1,
        "2" => 2,
        other if other.bytes().all(|byte| byte.is_ascii_digit()) => {
            return Err(WslParseError::UnsupportedVersion { line: line.into() })
        }
        _ => return Err(malformed()),
    };
    let state = match state_raw.as_str() {
        "Running" => DistributionState::Running,
        "Stopped" => DistributionState::Stopped,
        "Installing" => DistributionState::Installing,
        "Converting" => DistributionState::Converting,
        "Uninstalling" => DistributionState::Uninstalling,
        other => DistributionState::Other(other.into()),
    };
    Ok(Distribution {
        name,
        state,
        state_raw,
        wsl_version,
        is_default,
    })
}

#[cfg(test)]
mod tests;
