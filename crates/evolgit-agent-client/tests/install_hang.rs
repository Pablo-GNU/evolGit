//! A launcher that hangs must not hang the installer: each command has a
//! deadline, the child is killed and reaped, and no helper thread is left.
//!
//! One test, in its own process, so that the thread count is not disturbed by
//! other tests. It reads Linux procfs, so it only builds on Linux. NOT WSL proof.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

mod support;

use std::{
    fs, process,
    thread::sleep,
    time::{Duration, Instant},
};

use support::Fixture;

// The deadlines are comfortably above the cost of starting `/bin/sh` and one command
// on a cold, heavily loaded machine (a few milliseconds idle, but the tail grows with
// the load) and far below the 600 s the stand-in commands hang for, so a hung command
// is still detected, still at its own deadline, and still stopped.
const REQUEST: Duration = Duration::from_millis(1500);
const START: Duration = Duration::from_millis(5000);

fn threads() -> usize {
    fs::read_dir("/proc/self/task").unwrap().count()
}

/// Whether any process has `needle` in its command line.
fn running(needle: &str) -> bool {
    fs::read_dir("/proc").unwrap().flatten().any(|entry| {
        fs::read(entry.path().join("cmdline"))
            .map(|bytes| String::from_utf8_lossy(&bytes).contains(needle))
            .unwrap_or(false)
    })
}

#[test]
fn a_hung_launcher_is_killed_at_every_step_and_nothing_is_left_running() {
    let baseline = threads();
    // (program, which call of it, the step the error must name)
    let hangs = [
        ("printenv", 1, "resolve the home directory"),
        ("sha256sum", 1, "check the installed agent"),
        ("mkdir", 1, "create the install directory"),
        ("mktemp", 1, "create a temporary file"),
        ("dd", 1, "copy the agent"),
        ("sha256sum", 2, "verify the copy"),
        ("chmod", 1, "set the permissions"),
        ("sync", 1, "flush the copy to disk"),
        ("mv", 1, "move the agent into place"),
    ];
    for (index, (program, nth, step)) in hangs.into_iter().enumerate() {
        let fixture = Fixture::new();
        // Big enough that `dd` hangs with the pipe full.
        let bundle = fixture.bundle("agent", 4, "a", 300_000);
        let marker = format!("6{index:02}00.{}", process::id());
        fs::write(
            fixture.state().join("hang"),
            format!("{program} {nth} {marker}"),
        )
        .unwrap();
        let installer = fixture
            .installer("Debian", "0.1.0")
            .with_timeouts(REQUEST, START);

        let started = Instant::now();
        let error = installer.install(&bundle).unwrap_err();
        let took = started.elapsed();

        assert_eq!(error.code, "agent_failed", "{step}");
        assert!(
            error.message.contains("timed out"),
            "{step}: {}",
            error.message
        );
        assert!(error.message.contains(step), "{step}: {}", error.message);
        if program == "printenv" {
            // The first command may start a stopped distribution: it gets the longer timeout.
            assert!(
                took >= START - Duration::from_millis(100),
                "{step}: {took:?}"
            );
        } else {
            assert!(
                took >= REQUEST - Duration::from_millis(20),
                "{step}: {took:?}"
            );
            assert!(took < START, "{step}: {took:?}");
        }
        assert!(
            !running(&marker),
            "{step}: the hung command is still running"
        );
        // The temporary file of the interrupted step is gone and nothing was installed.
        assert_eq!(
            Fixture::entries(&fixture.agents().join("0.1.0")),
            [] as [&str; 0],
            "{step}"
        );
    }

    // The helper threads of every killed command are gone too.
    let mut after = threads();
    for _ in 0..40 {
        if after <= baseline {
            break;
        }
        sleep(Duration::from_millis(50));
        after = threads();
    }
    assert!(
        after <= baseline,
        "threads: {baseline} before, {after} after"
    );
}
