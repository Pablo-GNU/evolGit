//! Spawns the built agent binary and talks to it over pipes.

#![allow(clippy::unwrap_used)]

use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

use serde_json::{json, Value};

const AGENT: &str = env!("CARGO_BIN_EXE_evolgit-agent");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn run(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(AGENT)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Dropping the handle closes stdin, which is the EOF the agent exits on.
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn responses(output: &Output) -> Vec<Value> {
    String::from_utf8(output.stdout.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn stdio_session_answers_each_line_and_exits_zero_at_eof() {
    let output = run(
        &["--stdio"],
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n\
          {\"jsonrpc\":\"2.0\",\"id\":\"two\",\"method\":\"no_such_method\"}\n\
          this is not json\n",
    );

    assert_eq!(output.status.code(), Some(0));
    let got = responses(&output);
    assert_eq!(got.len(), 3);
    // `hello` also reports the machine's `git` when it can be probed; the
    // repository tests pin that field, so it is left out of this comparison.
    let mut hello = got[0].clone();
    if let Some(result) = hello.get_mut("result").and_then(Value::as_object_mut) {
        result.remove("git");
    }
    assert_eq!(
        hello,
        json!({"jsonrpc":"2.0","id":1,"result":{"agentVersion":VERSION,"protocolVersion":3}})
    );
    assert_eq!(
        got[1],
        json!({"jsonrpc":"2.0","id":"two","error":{"code":-32601,"message":"method not found: no_such_method"}})
    );
    assert_eq!(got[2]["id"], Value::Null);
    assert_eq!(got[2]["error"]["code"], -32700);
}

#[test]
fn oversize_line_is_answered_and_the_process_keeps_serving() {
    let mut input = vec![b'x'; 2 * 1024 * 1024];
    input.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n");
    let output = run(&["--stdio"], &input);

    assert_eq!(output.status.code(), Some(0));
    let got = responses(&output);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0]["error"]["code"], -32700);
    assert_eq!(got[1]["id"], 1);
    assert!(got[1]["result"].is_object());
}

#[test]
fn stdout_stays_empty_when_stdin_is_empty() {
    let output = run(&["--stdio"], b"");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
}

#[test]
fn version_flag_prints_the_agent_version() {
    let output = run(&["--version"], b"");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("evolgit-agent {VERSION}\n")
    );
}

#[test]
fn no_arguments_prints_usage_to_stderr_and_exits_two() {
    let output = run(&[], b"");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("usage: evolgit-agent"), "{stderr}");
    assert_eq!(stderr.lines().count(), 1);
}

#[test]
fn other_invocations_exit_two() {
    for args in [&["--bogus"][..], &["--stdio", "--version"], &["serve"]] {
        let output = run(args, b"");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}
