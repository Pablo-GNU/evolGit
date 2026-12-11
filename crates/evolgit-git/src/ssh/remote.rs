//! The SSH clone URL forms of this slice: scp-like and `ssh://` (S3).

use super::{SshError, DEFAULT_PORT};

/// A remote an SSH host key can be checked for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshRemote {
    /// The host as written in the URL, without brackets and without the port.
    pub host: String,
    pub port: u16,
    /// The user in the URL. It selects the managed clone's SSH configuration.
    pub user: Option<String>,
}

impl SshRemote {
    /// Parses `ssh://[user@]host[:port]/path` and `[user@]host:path`. Anything
    /// that is not an SSH remote (an `https`, `git` or `file` URL, or a local
    /// path) is [`SshError::NotApplicable`]; an SSH URL that cannot be used is
    /// [`SshError::InvalidUrl`].
    pub fn parse(url: &str) -> Result<Self, SshError> {
        let text = url.trim();
        if text.is_empty() {
            return Err(SshError::invalid(text, "the URL is empty"));
        }
        if let Some((scheme, rest)) = text.split_once("://") {
            if !scheme.eq_ignore_ascii_case("ssh") {
                return Err(SshError::NotApplicable { url: text.into() });
            }
            return parse_scheme(text, rest);
        }
        if looks_local(text) {
            return Err(SshError::NotApplicable { url: text.into() });
        }
        parse_scp_like(text)
    }

    /// The name `ssh` and `ssh-keygen -F` use for this host: the bare host for
    /// port 22, `[host]:port` otherwise.
    pub fn known_hosts_name(&self) -> String {
        host_spec(&self.host, self.port)
    }

    fn validated(self, url: &str) -> Result<Self, SshError> {
        validate_host(url, &self.host)?;
        if let Some(user) = &self.user {
            if user.is_empty() {
                return Err(SshError::invalid(url, "the user is empty"));
            }
            if user.starts_with('-') {
                return Err(SshError::invalid(url, "the user starts with '-'"));
            }
            if user.chars().any(char::is_whitespace) {
                return Err(SshError::invalid(url, "the user contains whitespace"));
            }
            if user.chars().any(forbidden_in_user) {
                return Err(SshError::invalid(
                    url,
                    "the user contains an invalid character",
                ));
            }
        }
        Ok(self)
    }
}

/// The `known_hosts` name of a host and port: the bare host for the default
/// port, `[host]:port` otherwise, as `ssh` writes it.
pub(super) fn host_spec(host: &str, port: u16) -> String {
    if port == DEFAULT_PORT {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

/// Where the host goes: an argument to `ssh-keyscan` and to `ssh-keygen -F`.
/// A host that starts with `-` would be read as an option, so it is refused;
/// whitespace, separators and control characters are refused with it, because
/// the host also becomes part of a `known_hosts` line.
fn validate_host(url: &str, host: &str) -> Result<(), SshError> {
    if host.is_empty() {
        return Err(SshError::invalid(url, "the host is empty"));
    }
    if host.starts_with('-') {
        return Err(SshError::invalid(url, "the host starts with '-'"));
    }
    if host.chars().any(char::is_whitespace) {
        return Err(SshError::invalid(url, "the host contains whitespace"));
    }
    if host.chars().any(forbidden_in_host) {
        return Err(SshError::invalid(
            url,
            "the host contains an invalid character",
        ));
    }
    Ok(())
}

/// The characters neither the host nor the user may contain: they end the
/// field they are in, so they would break the argument, the `known_hosts` line
/// or the tool's parsing of either.
fn forbidden_in_host(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '@' | '/' | '\\' | '[' | ']' | '"' | '\'' | ',' | ';' | '|'
        )
}

/// The user additionally refuses `:`, which separates the host from the path.
fn forbidden_in_user(c: char) -> bool {
    forbidden_in_host(c) || c == ':'
}

/// A scheme-less URL that is a local path, not a remote: an absolute or
/// relative path, a home-relative one, a Windows path with a drive letter or a
/// backslash, or text with no `:` at all.
fn looks_local(text: &str) -> bool {
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    text.starts_with('/')
        || text.starts_with('~')
        || text.starts_with('.')
        || text.contains('\\')
        || drive
        || !text.contains(':')
}

/// Parses `[user@]host:path` the way Git does: the first `:` ends the host, so
/// an `@` before it is the user and an `@` after it belongs to the path.
fn parse_scp_like(text: &str) -> Result<SshRemote, SshError> {
    let colon = text
        .find(':')
        .ok_or_else(|| SshError::invalid(text, "missing ':' before the path"))?;
    let (authority, path) = (&text[..colon], &text[colon + 1..]);
    if path.is_empty() {
        return Err(SshError::invalid(text, "the path is empty"));
    }
    let (user, host) = match authority.split_once('@') {
        Some((user, host)) => (Some(user.to_owned()), host),
        None => (None, authority),
    };
    SshRemote {
        host: host.to_owned(),
        port: DEFAULT_PORT,
        user,
    }
    .validated(text)
}

fn parse_scheme(url: &str, rest: &str) -> Result<SshRemote, SshError> {
    let authority = rest.split('/').next().unwrap_or_default();
    let (user, host_port) = match authority.rsplit_once('@') {
        Some((user, host_port)) => (Some(user.to_owned()), host_port),
        None => (None, authority),
    };
    let (host, port) = if let Some(bracketed) = host_port.strip_prefix('[') {
        let (inside, tail) = bracketed
            .split_once(']')
            .ok_or_else(|| SshError::invalid(url, "missing ']' after the address"))?;
        let port = match tail.strip_prefix(':') {
            Some(port) => parse_port(url, port)?,
            None if tail.is_empty() => DEFAULT_PORT,
            None => return Err(SshError::invalid(url, "unexpected text after the address")),
        };
        (inside.to_owned(), port)
    } else {
        match host_port.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), parse_port(url, port)?),
            None => (host_port.to_owned(), DEFAULT_PORT),
        }
    };
    SshRemote { host, port, user }.validated(url)
}

/// Git only passes -p when the SSH URL gives an explicit port. Otherwise
/// OpenSSH's Port option applies, including for the scp-like spelling.
pub(crate) fn explicit_port(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    match host.strip_prefix('[') {
        Some(host) => host
            .split_once(']')
            .is_some_and(|(_, tail)| tail.starts_with(':')),
        None => host.contains(':'),
    }
}

fn parse_port(url: &str, port: &str) -> Result<u16, SshError> {
    if port.is_empty() {
        return Err(SshError::invalid(url, "the port is empty"));
    }
    if !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(SshError::invalid(url, "the port is not a number"));
    }
    match port.parse::<u16>() {
        Ok(0) | Err(_) => Err(SshError::invalid(url, "the port is out of range")),
        Ok(port) => Ok(port),
    }
}
