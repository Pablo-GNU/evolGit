//! `wsl --list --verbose` through a fake `wsl`: a `/bin/sh` script. This is NOT
//! WSL proof: the real bytes are pinned by the parser's fixtures in `evolgit-core`.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod support;

use std::{
    ffi::OsString,
    fs,
    time::{Duration, Instant},
};

use evolgit_agent_client::list_verbose;

use support::TempDir;

fn fake(dir: &TempDir, body: &str) -> Vec<OsString> {
    let script = dir.path("fake-wsl.sh");
    fs::write(&script, body).unwrap();
    vec![script.into()]
}

#[test]
fn returns_the_bytes_untouched_and_asks_for_exactly_list_verbose() {
    let dir = TempDir::new();
    // UTF-16LE, as `wsl.exe` prints it: decoding is the caller's.
    fs::write(dir.path("out.bin"), b"N\0A\0M\0E\0\r\0\n\0").unwrap();
    let body = format!(
        "printf '%s\\n' \"$*\" > '{}'\ncat '{}'\n",
        dir.path("args").display(),
        dir.path("out.bin").display()
    );
    let prefix = fake(&dir, &body);

    let output = list_verbose("/bin/sh".as_ref(), &prefix, Duration::from_secs(10)).unwrap();

    assert!(output.success);
    assert_eq!(output.stdout, b"N\0A\0M\0E\0\r\0\n\0");
    assert_eq!(
        fs::read_to_string(dir.path("args")).unwrap(),
        "--list --verbose\n"
    );
}

#[test]
fn a_failing_listing_hands_back_its_status_and_both_streams() {
    let dir = TempDir::new();
    let prefix = fake(&dir, "echo out\necho 'no distributions' >&2\nexit 3\n");

    let output = list_verbose("/bin/sh".as_ref(), &prefix, Duration::from_secs(10)).unwrap();

    assert!(!output.success);
    assert_eq!(output.stdout, b"out\n");
    assert_eq!(output.stderr, b"no distributions\n");
}

#[test]
fn a_missing_launcher_is_wsl_unavailable() {
    let error = list_verbose(
        "/evolgit-no-such-wsl".as_ref(),
        &[],
        Duration::from_secs(10),
    )
    .unwrap_err();
    assert_eq!(error.code, "wsl_unavailable");
}

#[test]
fn a_launcher_that_exists_but_cannot_be_started_is_wsl_unavailable() {
    let dir = TempDir::new();
    // Present, but not executable: spawning it fails with "Permission denied".
    fs::write(dir.path("wsl"), "#!/bin/sh\n").unwrap();

    let error = list_verbose(&dir.path("wsl"), &[], Duration::from_secs(10)).unwrap_err();

    assert_eq!(error.code, "wsl_unavailable");
    assert!(
        error.message.contains("Could not start"),
        "{}",
        error.message
    );
}

#[test]
fn a_hung_listing_is_killed_at_its_deadline() {
    let dir = TempDir::new();
    let prefix = fake(&dir, "exec sleep 30\n");
    let started = Instant::now();

    let error = list_verbose("/bin/sh".as_ref(), &prefix, Duration::from_millis(300)).unwrap_err();

    assert_eq!(error.code, "wsl_list_failed");
    assert!(error.message.contains("timed out"), "{}", error.message);
    assert!(
        error.message.contains("list the distributions"),
        "{}",
        error.message
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}
