//! How this environment resolves, reads and appends its `known_hosts`.
//!
//! Resolution is the environment's own: `ssh -G` reports the `ssh_config` that
//! applies without connecting. The clone runner requires this result from
//! the same binary Git will invoke. The standalone inspector has a fallback
//! for unavailable `ssh`: `<home>/.ssh/known_hosts`, no system file, plain entries.
//!
//! Reads and writes never rewrite a file: entries are looked up with
//! `ssh-keygen -F`, which also understands hashed entries, and an acceptance is
//! one append. A new entry is hashed through `ssh-keygen -H` in a disposable
//! file when the environment asked for `HashKnownHosts yes`.

use super::{remote::host_spec, tools, SshError, SshRemote};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The configuration that decides where a host key is looked up and written.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SshConfig {
    /// The host `ssh` would use, after its own `Host` and `Hostname` rules.
    pub host_name: String,
    pub port: u16,
    pub user_known_hosts: Vec<PathBuf>,
    pub global_known_hosts: Vec<PathBuf>,
    pub hash_known_hosts: bool,
    pub host_key_alias: Option<String>,
}

impl SshConfig {
    /// The file an acceptance appends to: the first user file, as `ssh` writes it.
    pub fn write_target(&self) -> Option<&Path> {
        self.user_known_hosts.first().map(PathBuf::as_path)
    }
}

/// One entry of a `known_hosts` file for this host.
pub(super) struct Entry {
    pub key_type: String,
    pub blob: String,
}

/// The `known_hosts` name of a host and port, as `ssh` writes it.
pub(super) fn host_name(config: &SshConfig) -> String {
    config
        .host_key_alias
        .clone()
        .unwrap_or_else(|| host_spec(&config.host_name, config.port))
}

/// Parses an `ssh -G` output over the URL's own host and port.
pub(super) fn parse_config(remote: &SshRemote, text: &str, home: Option<&Path>) -> SshConfig {
    let mut config = fallback_config(remote, home);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "hostname" if !value.is_empty() => config.host_name = value.to_owned(),
            "port" => {
                config.port = value
                    .parse()
                    .ok()
                    .filter(|port: &u16| *port > 0)
                    .unwrap_or(config.port);
            }
            "hashknownhosts" => config.hash_known_hosts = value.eq_ignore_ascii_case("yes"),
            "hostkeyalias" if !value.eq_ignore_ascii_case("none") => {
                config.host_key_alias = Some(value.to_owned());
            }
            "userknownhostsfile" => config.user_known_hosts = files(value, home),
            "globalknownhostsfile" => config.global_known_hosts = files(value, home),
            _ => {}
        }
    }
    config
}

/// What applies when `ssh` cannot say: the URL's host and port, the default
/// user file under `home`, no system file and plain entries.
pub(super) fn fallback_config(remote: &SshRemote, home: Option<&Path>) -> SshConfig {
    SshConfig {
        host_name: remote.host.clone(),
        port: remote.port,
        user_known_hosts: home
            .map(|home| vec![home.join(".ssh").join("known_hosts")])
            .unwrap_or_default(),
        global_known_hosts: Vec::new(),
        hash_known_hosts: false,
        host_key_alias: None,
    }
}

/// The managed clone path must not guess where a file lives. ssh -G emits
/// an unquoted list; refuse entries we cannot read as absolute paths.
pub(super) fn clone_config(remote: &SshRemote, text: &str) -> Option<SshConfig> {
    fn resolved_files(value: &str) -> Option<Vec<PathBuf>> {
        if value.eq_ignore_ascii_case("none") {
            return Some(Vec::new());
        }
        if value.is_empty() {
            return None;
        }
        value
            .split_whitespace()
            .map(|file| {
                if file.contains(['%', '\u{fffd}']) || file.contains("${") {
                    return None;
                }
                #[cfg(windows)]
                let path = match file.strip_prefix("__PROGRAMDATA__") {
                    Some(rest) => PathBuf::from(std::env::var_os("PROGRAMDATA")?)
                        .join(rest.trim_start_matches(['/', '\\'])),
                    None => PathBuf::from(file),
                };
                #[cfg(not(windows))]
                let path = PathBuf::from(file);
                path.is_absolute().then_some(path)
            })
            .collect()
    }
    let mut config = parse_config(remote, text, None);
    let list = |name| text.lines().find_map(|line| line.strip_prefix(name));
    config.user_known_hosts = resolved_files(list("userknownhostsfile ")?)?;
    config.global_known_hosts = resolved_files(list("globalknownhostsfile ")?)?;
    Some(config)
}

/// A space-separated known_hosts list from ssh -G, with ~ expanded through home
/// for the standalone inspector.
fn files(value: &str, home: Option<&Path>) -> Vec<PathBuf> {
    value
        .split_whitespace()
        .filter(|path| !path.eq_ignore_ascii_case("none"))
        .filter_map(|path| match path.strip_prefix('~') {
            Some(rest) => {
                let home = home?;
                Some(home.join(rest.trim_start_matches('/')))
            }
            None => Some(PathBuf::from(path)),
        })
        .collect()
}

/// Reads the entries of every configured file for this host, asking
/// `ssh-keygen -F` for each one because it also matches hashed entries.
pub(super) fn lookup(
    config: &SshConfig,
    keygen: &Path,
    home: Option<&Path>,
    timeout: Duration,
) -> Result<Vec<Entry>, SshError> {
    let name = host_name(config);
    let mut entries = Vec::new();
    for file in config
        .user_known_hosts
        .iter()
        .chain(config.global_known_hosts.iter())
    {
        // `ssh-keygen -F` refuses a file that does not exist; a file that is
        // not there knows nothing.
        if !file.is_file() {
            continue;
        }
        let file = file.display().to_string();
        let output = tools::run(
            keygen,
            "ssh-keygen",
            &["-F", &name, "-f", &file],
            None,
            home,
            timeout,
            None,
        )?;
        match output.code {
            Some(0) => entries.extend(parse_entries(&output.stdout)),
            // Not in this file.
            Some(1) => {}
            _ => {
                return Err(SshError::ToolFailed {
                    tool: "ssh-keygen".into(),
                    code: output.code,
                    stderr: output.stderr,
                })
            }
        }
    }
    Ok(entries)
}

/// The `known_hosts` lines `ssh-keygen -F` printed, as key type and key
/// material. Comment lines and lines that are not a `type base64` pair (which
/// this never writes) are skipped, markers such as `@cert-authority` included.
fn parse_entries(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            let at = usize::from(fields.first()?.starts_with('@'));
            let key_type = *fields.get(at + 1)?;
            let blob = *fields.get(at + 2)?;
            tools::is_key_pair(key_type, blob).then(|| Entry {
                key_type: key_type.to_owned(),
                blob: blob.to_owned(),
            })
        })
        .collect()
}

/// Prepares one entry without touching the actual trust store. Hashing may
/// invoke `ssh-keygen` on a disposable file.
pub(super) fn prepare_entry(
    path: &Path,
    host_name: &str,
    public_key: &str,
    hash: bool,
    keygen: &Path,
    home: Option<&Path>,
    timeout: Duration,
) -> Result<String, SshError> {
    let field_ok =
        |text: &str| !text.is_empty() && !text.chars().any(|c| c.is_control() || c.is_whitespace());
    let key_fields_ok = public_key
        .split_once(' ')
        .is_some_and(|(key_type, blob)| field_ok(key_type) && field_ok(blob));
    if !key_fields_ok || !field_ok(host_name) {
        return Err(SshError::KnownHostsWrite {
            path: path.into(),
            kind: io::ErrorKind::InvalidInput,
            message: "the accepted key is not a single `type base64` line".into(),
        });
    }
    let entry = format!("{host_name} {public_key}");
    if hash {
        hashed_line(&entry, keygen, home, timeout)
    } else {
        Ok(entry)
    }
}

/// Appends a prepared entry as a single new line, creating the file and its
/// directory if needed. Existing bytes are never rewritten, moved or removed.
pub(super) fn append(path: &Path, line: &str) -> Result<(), SshError> {
    if let Some(directory) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        if !directory.exists() {
            fs::create_dir_all(directory).map_err(|error| write_error(path, &error))?;
            // The SSH directory is private to the user; the file is too.
            restrict(directory, 0o700)?;
        }
    }
    let ends_without_newline = fs::read(path).is_ok_and(|bytes| {
        bytes
            .last()
            .is_some_and(|last| *last != b'\n' && *last != b'\r')
    });
    let mut options = fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Only a file this creates gets this mode; an existing one is left alone.
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| write_error(path, &error))?;
    let mut text = String::with_capacity(line.len() + 2);
    if ends_without_newline {
        // The previous entry had no trailing newline: keep it a line of its own.
        text.push('\n');
    }
    text.push_str(line);
    text.push('\n');
    // One write on a descriptor opened for append: existing bytes are never
    // rewritten, moved or removed, and a crash can lose the new line but cannot
    // corrupt what was already there.
    file.write_all(text.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|error| write_error(path, &error))
}

/// Hashes a `host type base64` line for a `HashKnownHosts yes` environment.
/// `ssh-keygen -H` rewrites the file it is given, so it is given a disposable
/// file that holds only this line; the real `known_hosts` is never rewritten.
fn hashed_line(
    entry: &str,
    keygen: &Path,
    home: Option<&Path>,
    timeout: Duration,
) -> Result<String, SshError> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "evolgit-known-hosts-{}-{nonce}-{sequence}",
        process::id()
    ));
    fs::write(&file, format!("{entry}\n"))?;
    let path = file.display().to_string();
    let output = tools::run(
        keygen,
        "ssh-keygen",
        &["-H", "-f", &path],
        None,
        home,
        timeout,
        None,
    );
    // `ssh-keygen -H` keeps the original as `<file>.old`.
    let mut backup = file.as_os_str().to_owned();
    backup.push(".old");
    let read = fs::read_to_string(&file);
    let _ = fs::remove_file(&file);
    let _ = fs::remove_file(PathBuf::from(backup));
    let output = output?;
    if !output.success {
        return Err(SshError::ToolFailed {
            tool: "ssh-keygen".into(),
            code: output.code,
            stderr: output.stderr,
        });
    }
    let line = read?
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("|1|"))
        .map(str::to_owned);
    line.ok_or_else(|| SshError::ToolFailed {
        tool: "ssh-keygen".into(),
        code: output.code,
        stderr: "hashing the new known_hosts entry produced no entry".into(),
    })
}

fn write_error(path: &Path, error: &io::Error) -> SshError {
    SshError::KnownHostsWrite {
        path: path.into(),
        kind: error.kind(),
        message: error.to_string(),
    }
}

/// A directory this module created is private to the user. On Windows the
/// inherited ACL decides, which is UNVERIFIED.
#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<(), SshError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| write_error(path, &error))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> Result<(), SshError> {
    Ok(())
}
