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

const UTF16_SNIFF_BYTES: usize = 64;

/// Decodes by content: UTF-16LE (default for `wsl.exe`, with or without BOM)
/// or UTF-8 (`WSL_UTF8=1`). Text in UTF-16LE has NUL high bytes for most
/// characters; UTF-8 text never contains NUL.
pub fn decode_wsl_output(bytes: &[u8]) -> Result<String, WslParseError> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16le(rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return decode_utf8(rest);
    }
    let head = &bytes[..bytes.len().min(UTF16_SNIFF_BYTES)];
    let high_bytes = head.iter().skip(1).step_by(2);
    let (total, nul) = high_bytes.fold((0, 0), |(total, nul), &byte| {
        (total + 1, nul + usize::from(byte == 0))
    });
    if total > 0 && nul * 2 >= total {
        decode_utf16le(bytes)
    } else {
        decode_utf8(bytes)
    }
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

/// The first non-blank line is the header and is skipped, whatever language it
/// is in. Output with no data rows (including wsl.exe's "no installed
/// distributions" message) yields an empty list; once any line looks like a
/// row (its last field is a number), every non-blank line must parse.
pub fn parse_list_verbose(text: &str) -> Result<Vec<Distribution>, WslParseError> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    lines.next();
    let rows: Vec<&str> = lines.collect();
    if !rows.iter().any(|row| looks_like_row(row)) {
        return Ok(Vec::new());
    }
    rows.into_iter().map(parse_row).collect()
}

fn looks_like_row(line: &str) -> bool {
    line.split_whitespace()
        .next_back()
        .is_some_and(|field| field.bytes().all(|byte| byte.is_ascii_digit()))
}

fn parse_row(line: &str) -> Result<Distribution, WslParseError> {
    let malformed = || WslParseError::MalformedRow { line: line.into() };
    let trimmed = line.trim_start();
    let (is_default, rest) = match trimmed.strip_prefix('*') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let [name, .., state_raw, version] = fields.as_slice() else {
        return Err(malformed());
    };
    let wsl_version = match *version {
        "1" => 1,
        "2" => 2,
        other if other.bytes().all(|byte| byte.is_ascii_digit()) => {
            return Err(WslParseError::UnsupportedVersion { line: line.into() })
        }
        _ => return Err(malformed()),
    };
    let state = match *state_raw {
        "Running" => DistributionState::Running,
        "Stopped" => DistributionState::Stopped,
        "Installing" => DistributionState::Installing,
        "Converting" => DistributionState::Converting,
        "Uninstalling" => DistributionState::Uninstalling,
        other => DistributionState::Other(other.into()),
    };
    Ok(Distribution {
        name: (*name).into(),
        state,
        state_raw: (*state_raw).into(),
        wsl_version,
        is_default,
    })
}

#[cfg(test)]
mod tests;
