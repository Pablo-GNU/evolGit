//! Parses and classifies locations independently of the host OS.

use crate::CoreError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InputPath(String);

impl InputPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocationKind {
    Native,
    WslUnc { distro: String },
    WindowsMountedInWsl,
    OtherUnc,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocationWarning {
    WslUncPath { distro: String },
    SlowWindowsMount,
}

/// Accepts absolute paths only. Preserves whitespace inside a quoted path.
pub fn parse_input_path(raw: &str) -> Result<InputPath, CoreError> {
    let path = raw.trim();
    let path = ['"', '\'']
        .iter()
        .find_map(|&quote| path.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(path);

    let invalid = invalid_path;
    if path.trim().is_empty() {
        return Err(invalid("path is empty"));
    }
    if path.contains('\0') {
        return Err(invalid("path contains a NUL byte"));
    }

    if let Some(drive) = path.strip_prefix(r"\\?\") {
        if is_drive_absolute(drive) {
            return Ok(InputPath(drive.into()));
        }
    } else if path.starts_with('/') || is_drive_absolute(path) || is_unc(path) {
        return Ok(InputPath(path.into()));
    }

    Err(invalid("expected an absolute Unix, drive, or UNC path"))
}

/// The refusal of a path that is not an absolute Unix, drive, or UNC path, in the
/// words `parse_input_path` and `route_location_on` share.
fn invalid_path(reason: &str) -> CoreError {
    CoreError::InvalidPath {
        reason: reason.into(),
    }
}

/// Classifies paths without consulting the filesystem. Only Windows treats
/// `//host/share` as UNC; elsewhere it is an ordinary local path.
pub fn classify_location(path: &str) -> LocationKind {
    classify_location_on(Host::current(), path)
}

/// `classify_location` for a given host.
pub fn classify_location_on(host: Host, path: &str) -> LocationKind {
    if host == Host::Windows || path.starts_with(r"\\") {
        if let Some((distro, _)) = wsl_unc_parts(path) {
            return LocationKind::WslUnc {
                distro: distro.into(),
            };
        }
    }
    if path.starts_with(r"\\") {
        return LocationKind::OtherUnc;
    }

    if let Some(mount) = path.strip_prefix("/mnt/") {
        if matches!(mount.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z'] | [b'a'..=b'z' | b'A'..=b'Z', b'/', ..])
        {
            return LocationKind::WindowsMountedInWsl;
        }
    }

    LocationKind::Native
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Route {
    Native { path: String },
    Wsl { distro: String, linux_path: String },
}

/// The operating system EvolGit itself runs on. Injected so that the Windows
/// rules can be tested anywhere; `Host::current()` is the real one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Host {
    Windows,
    Linux,
}

impl Host {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// `route_location_on` for a given host. On Windows a bare absolute Linux path
/// (`/home/...`, `/mnt/c/...`: it starts with `/` and is not a `//host/share`
/// UNC path) is refused: it belongs to no environment, and neither Windows Git
/// nor an agent may guess one. A leading `//` is a UNC path's forward-slash
/// spelling on Windows, never a Unix root, so a `//` path that names no share
/// (a doubled separator before the share's name included) is refused as an
/// invalid path, in the same words as its backslash spelling, instead of being
/// advised to be written as a WSL path. On Linux nothing changes.
pub fn route_location_on(
    host: Host,
    path: &str,
    enabled_distros: &[String],
) -> Result<Route, CoreError> {
    if host == Host::Windows && path.starts_with('/') && !is_unc(path) {
        if path.starts_with("//") {
            return Err(invalid_path(
                "expected an absolute Unix, drive, or UNC path",
            ));
        }
        return Err(CoreError::LinuxPathOnWindows { path: path.into() });
    }
    Ok(route(host, path, enabled_distros))
}

/// Picks the executor for an already parsed path. A WSL UNC path goes to its
/// distro only when that distro is enabled (compared case-insensitively); the
/// result carries the enabled spelling. Everything else stays native.
pub fn route_location(path: &str, enabled_distros: &[String]) -> Route {
    route(Host::current(), path, enabled_distros)
}

fn route(host: Host, path: &str, enabled_distros: &[String]) -> Route {
    if let LocationKind::WslUnc { distro } = classify_location_on(host, path) {
        if let Some(enabled) = enabled_distros
            .iter()
            .find(|name| name.eq_ignore_ascii_case(&distro))
        {
            // `classify_location_on` answered `WslUnc`, so these parts exist.
            let segments = wsl_unc_parts(path)
                .map(|(_, segments)| segments)
                .unwrap_or_default();
            return Route::Wsl {
                distro: enabled.clone(),
                linux_path: format!("/{}", segments.join("/")),
            };
        }
    }
    Route::Native { path: path.into() }
}

/// These warnings do not change which Git executable is used.
pub fn warnings(kind: LocationKind) -> Vec<LocationWarning> {
    match kind {
        LocationKind::WslUnc { distro } => vec![LocationWarning::WslUncPath { distro }],
        LocationKind::WindowsMountedInWsl => vec![LocationWarning::SlowWindowsMount],
        LocationKind::Native | LocationKind::OtherUnc => Vec::new(),
    }
}

fn is_drive_absolute(path: &str) -> bool {
    matches!(
        path.as_bytes(),
        [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\' | b'/', ..]
    )
}

/// Whether `path` names a UNC share: a host and a share after its leading `\\` or
/// `//`. It is a share only where both are there, so `\\server\\share` (an empty
/// share) is not one, as in slice 1. A repeated separator after the host is tolerated
/// only where it names the same path — the WSL hosts
/// ([`wsl_unc_parts`], `T7`, `T8`).
fn is_unc(path: &str) -> bool {
    unc_share(path).is_some() || wsl_unc_parts(path).is_some()
}

/// A UNC path's host and share, as typed: `\\host\share` and `//host/share`. An empty
/// field is not filled by the next one, so a repeated separator before the share's
/// name is not that share.
fn unc_share(path: &str) -> Option<(&str, &str)> {
    let prefix = path
        .strip_prefix(r"\\")
        .or_else(|| path.strip_prefix("//"))?;
    let mut fields = prefix.split(['\\', '/']);
    let (host, share) = (fields.next()?, fields.next()?);
    (!host.is_empty() && !share.is_empty()).then_some((host, share))
}

/// A WSL UNC path's distribution and the segments of its path inside that
/// distribution. Repeated separators are dropped, so a doubled separator after the
/// host (`\\wsl.localhost\\Debian\home`) is the same path as `\\wsl.localhost\Debian\home`.
fn wsl_unc_parts(path: &str) -> Option<(&str, Vec<&str>)> {
    let mut fields = unc_fields(path)?;
    let server = fields.next()?;
    if !(server.eq_ignore_ascii_case("wsl$") || server.eq_ignore_ascii_case("wsl.localhost")) {
        return None;
    }
    Some((fields.next()?, fields.collect()))
}

/// What follows a path's leading `\\` or `//`, with repeated separators dropped.
fn unc_fields(path: &str) -> Option<impl Iterator<Item = &str>> {
    let prefix = path
        .strip_prefix(r"\\")
        .or_else(|| path.strip_prefix("//"))?;
    Some(prefix.split(['\\', '/']).filter(|field| !field.is_empty()))
}

#[cfg(test)]
mod tests;
