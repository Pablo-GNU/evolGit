//! Restart backoff and the stderr hints of the launcher.

use std::time::Duration;

use evolgit_core::wsl::decode_wsl_stderr;

/// Exponential restart delay: `initial`, doubling per consecutive failure,
/// capped; a successful request resets it.
#[derive(Clone, Copy, Debug)]
pub struct Backoff {
    initial: Duration,
    cap: Duration,
    failures: u32,
}

impl Backoff {
    pub fn new(initial: Duration, cap: Duration) -> Self {
        Self {
            initial,
            cap,
            failures: 0,
        }
    }

    /// How long to wait after the latest failure before starting again.
    pub fn delay(&self) -> Duration {
        let Some(doublings) = self.failures.checked_sub(1) else {
            return Duration::ZERO;
        };
        let factor = 1u32.checked_shl(doublings).unwrap_or(u32::MAX);
        self.initial.saturating_mul(factor).min(self.cap)
    }

    pub fn record_failure(&mut self) {
        self.failures = self.failures.saturating_add(1);
    }

    pub fn record_success(&mut self) {
        self.failures = 0;
    }
}

/// What the launcher's stderr says about why the agent did not start. Only a
/// hint: the wording is the launcher's and may be localised.
#[derive(Debug, Eq, PartialEq)]
pub enum Hint {
    WslUnavailable,
    DistroNotFound,
    AgentNotInstalled,
}

/// Stderr as text, decoded by content: UTF-16LE (what `wsl.exe` writes unless
/// told otherwise, with or without BOM) or UTF-8, so accented text survives.
pub fn stderr_text(stderr: &[u8]) -> String {
    decode_wsl_stderr(stderr).trim().to_owned()
}

/// Matches the identifiers `wsl.exe` prints next to its localised messages
/// (they do not depend on the Windows language), then English wording. Both the
/// distribution-not-found identifier and the failed `execvpe` line were captured
/// on a Spanish-locale Windows (the `execvpe` line is English: it comes from the
/// Linux side). `WSL_E_WSL_OPTIONAL_COMPONENT_REQUIRED` is from memory and
/// unverified on a real machine.
pub fn classify_stderr(stderr: &[u8]) -> Option<Hint> {
    let text = stderr_text(stderr).to_lowercase();
    let exec_failed_missing =
        text.contains("execvpe(") && text.contains("no such file or directory");
    [
        ("wsl_e_distro_not_found", Hint::DistroNotFound),
        (
            "there is no distribution with the supplied name",
            Hint::DistroNotFound,
        ),
        (
            "wsl_e_wsl_optional_component_required",
            Hint::WslUnavailable,
        ),
        (
            "windows subsystem for linux is not installed",
            Hint::WslUnavailable,
        ),
    ]
    .into_iter()
    .find_map(|(pattern, hint)| text.contains(pattern).then_some(hint))
    .or(exec_failed_missing.then_some(Hint::AgentNotInstalled))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{classify_stderr, stderr_text, Backoff, Hint};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn the_delay_doubles_from_250_ms_up_to_5_s() {
        let mut backoff = Backoff::new(ms(250), ms(5000));
        assert_eq!(backoff.delay(), Duration::ZERO);
        let mut delays = Vec::new();
        for _ in 0..7 {
            backoff.record_failure();
            delays.push(backoff.delay());
        }
        assert_eq!(delays, [250, 500, 1000, 2000, 4000, 5000, 5000].map(ms));
    }

    #[test]
    fn a_success_resets_the_delay() {
        let mut backoff = Backoff::new(ms(250), ms(5000));
        backoff.record_failure();
        backoff.record_failure();
        backoff.record_success();
        assert_eq!(backoff.delay(), Duration::ZERO);
        backoff.record_failure();
        assert_eq!(backoff.delay(), ms(250));
    }

    #[test]
    fn many_failures_neither_overflow_nor_exceed_the_cap() {
        let mut backoff = Backoff::new(ms(250), ms(5000));
        for _ in 0..200 {
            backoff.record_failure();
        }
        assert_eq!(backoff.delay(), ms(5000));
    }

    #[test]
    fn recognises_the_launcher_messages() {
        for (text, hint) in [
            (
                "There is no distribution with the supplied name.",
                Hint::DistroNotFound,
            ),
            (
                "The Windows Subsystem for Linux is not installed. You can install by running 'wsl.exe --install'.",
                Hint::WslUnavailable,
            ),
            (
                "execvpe(/home/u/.local/share/evolgit/agent/0.0.0/evolgit-agent) failed: No such file or directory",
                Hint::AgentNotInstalled,
            ),
        ] {
            assert_eq!(classify_stderr(text.as_bytes()), Some(hint), "{text}");
        }
        assert_eq!(classify_stderr(b"boom"), None);
        assert_eq!(classify_stderr(b""), None);
    }

    #[test]
    fn recognises_utf16le_output() {
        let text = "There is no distribution with the supplied name.\r\n";
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(classify_stderr(&utf16), Some(Hint::DistroNotFound));
    }

    #[test]
    fn a_missing_distribution_wins_over_a_missing_file() {
        let both = "There is no distribution with the supplied name. No such file or directory";
        assert_eq!(classify_stderr(both.as_bytes()), Some(Hint::DistroNotFound));
    }

    /// Captured on a Spanish-locale Windows, 2026-12-08 (`wsl -d NoExiste --exec true`).
    const SPANISH_DISTRO_NOT_FOUND: &str = "No hay ninguna distribución con el nombre proporcionado.\r\nCódigo de error: Wsl/Service/WSL_E_DISTRO_NOT_FOUND";
    /// Same machine (`wsl -d Debian --exec /home/user/no-existe --stdio`);
    /// the Linux side speaks English.
    const MISSING_AGENT: &str = "<3>WSL (23828 - Relay) ERROR: CreateProcessCommon:818: execvpe(/home/user/no-existe) failed: No such file or directory";

    fn utf16le(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn pins_the_real_spanish_windows_messages() {
        for bytes in [
            SPANISH_DISTRO_NOT_FOUND.as_bytes().to_vec(),
            utf16le(SPANISH_DISTRO_NOT_FOUND),
        ] {
            assert_eq!(classify_stderr(&bytes), Some(Hint::DistroNotFound));
        }
        for bytes in [MISSING_AGENT.as_bytes().to_vec(), utf16le(MISSING_AGENT)] {
            assert_eq!(classify_stderr(&bytes), Some(Hint::AgentNotInstalled));
        }
        // Tolerant of the process id and the source line.
        let other = MISSING_AGENT
            .replace("23828", "7")
            .replace(":818:", ":1204:");
        assert_eq!(
            classify_stderr(other.as_bytes()),
            Some(Hint::AgentNotInstalled)
        );
    }

    #[test]
    fn a_missing_file_is_only_a_missing_agent_when_the_exec_failed() {
        // Some other program's error says nothing about the agent.
        assert_eq!(classify_stderr(b"cat: x: No such file or directory"), None);
        // An exec that failed for another reason is not "not installed".
        let denied = "execvpe(/home/u/agent) failed: Permission denied";
        assert_eq!(classify_stderr(denied.as_bytes()), None);
    }

    #[test]
    fn recognises_the_locale_independent_wsl_error_identifiers() {
        // The identifier alone, without any localised wording.
        assert_eq!(
            classify_stderr(b"Wsl/WSL_E_WSL_OPTIONAL_COMPONENT_REQUIRED"),
            Some(Hint::WslUnavailable)
        );
    }

    #[test]
    fn spanish_messages_keep_their_accents_in_every_encoding() {
        for text in [SPANISH_DISTRO_NOT_FOUND, MISSING_AGENT] {
            let mut bom = vec![0xFF, 0xFE];
            bom.extend(utf16le(text));
            for bytes in [text.as_bytes().to_vec(), utf16le(text), bom] {
                assert_eq!(stderr_text(&bytes), text);
                let hint = if text == MISSING_AGENT {
                    Hint::AgentNotInstalled
                } else {
                    Hint::DistroNotFound
                };
                assert_eq!(classify_stderr(&bytes), Some(hint));
            }
        }
        assert!(stderr_text(&utf16le(SPANISH_DISTRO_NOT_FOUND))
            .starts_with("No hay ninguna distribución con el nombre proporcionado."));
    }

    #[test]
    fn a_tail_cut_inside_a_utf16_unit_is_still_decoded() {
        let bytes = utf16le(SPANISH_DISTRO_NOT_FOUND);
        // An odd offset leaves the first byte as half a unit.
        assert_eq!(
            stderr_text(&bytes[1..]),
            "o hay ninguna distribución con el nombre proporcionado.\r\nCódigo de error: Wsl/Service/WSL_E_DISTRO_NOT_FOUND"
        );
        // A dangling last byte does not corrupt the rest.
        assert_eq!(
            stderr_text(&bytes[..bytes.len() - 1]),
            &SPANISH_DISTRO_NOT_FOUND[..SPANISH_DISTRO_NOT_FOUND.len() - 1]
        );
    }
}
