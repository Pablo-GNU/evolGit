//! Request dispatch over the line framing.

use std::io::{self, BufRead, Write};

use evolgit_core::RepositoryService;
use evolgit_wire::dto::GitDto;
use serde::Serialize;
use serde_json::Value;

use crate::framing::{self, Frame, MAX_LINE_BYTES, MAX_RESPONSE_BYTES};
use crate::methods::RepositoryMethods;
use crate::protocol::{Request, Response, RpcError};

pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROTOCOL_VERSION: u32 = 2;

/// A set of pluggable methods. Return [`RpcError::method_not_found`] for a
/// method the handler does not know.
pub trait Handler {
    fn handle(&mut self, method: &str, params: Option<Value>) -> Result<Value, RpcError>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
    agent_version: &'static str,
    protocol_version: u32,
    /// The Git the agent runs; absent when it cannot be probed (missing, too old).
    #[serde(skip_serializing_if = "Option::is_none")]
    git: Option<GitDto>,
}

/// The agent's methods: `hello` and the read-only repository methods.
#[derive(Default)]
pub struct AgentHandler {
    repositories: RepositoryMethods,
}

impl Handler for AgentHandler {
    fn handle(&mut self, method: &str, params: Option<Value>) -> Result<Value, RpcError> {
        match method {
            "hello" if has_arguments(params.as_ref()) => {
                Err(RpcError::invalid_params("hello takes no parameters"))
            }
            "hello" => serde_json::to_value(Hello {
                agent_version: AGENT_VERSION,
                protocol_version: PROTOCOL_VERSION,
                git: RepositoryService::new()
                    .git_capabilities()
                    .ok()
                    .map(GitDto::from),
            })
            .map_err(|error| RpcError::internal_error(error.to_string())),
            "open_repository" => self.repositories.open_repository(params),
            "list_worktrees" => self.repositories.list_worktrees(params),
            "worktree_status" => self.repositories.worktree_status(params),
            "close_repository" => self.repositories.close_repository(params),
            other => Err(RpcError::method_not_found(other)),
        }
    }
}

/// Non-empty params; the envelope already rejects non-structured ones.
fn has_arguments(params: Option<&Value>) -> bool {
    match params {
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
        _ => false,
    }
}

/// Serves requests until the input reaches EOF. Only I/O errors on the
/// transport are returned; everything else is answered in-band.
pub fn serve<R: BufRead, W: Write, H: Handler>(
    reader: R,
    writer: W,
    handler: &mut H,
) -> io::Result<()> {
    serve_limited(reader, writer, handler, MAX_RESPONSE_BYTES)
}

/// [`serve`] with the response line limit as a parameter, so tests need not
/// build 32 MiB of data.
fn serve_limited<R: BufRead, W: Write, H: Handler>(
    mut reader: R,
    mut writer: W,
    handler: &mut H,
    max_response: usize,
) -> io::Result<()> {
    loop {
        let response = match framing::read_frame(&mut reader)? {
            Frame::Eof => return Ok(()),
            Frame::Line(line) => dispatch(handler, &line),
            Frame::Oversize => Some(Response::failure(
                None,
                RpcError::parse_error(format!("request line exceeds {MAX_LINE_BYTES} bytes")),
            )),
            Frame::InvalidUtf8 => Some(Response::failure(
                None,
                RpcError::parse_error("request line is not valid UTF-8"),
            )),
        };
        if let Some(response) = response {
            framing::write_response(&mut writer, &response, max_response)?;
        }
    }
}

/// Answers one request line; `None` for a notification.
fn dispatch<H: Handler>(handler: &mut H, line: &str) -> Option<Response> {
    let value = match serde_json::from_str::<Value>(line) {
        Ok(value) => value,
        Err(error) => {
            return Some(Response::failure(
                None,
                RpcError::parse_error(error.to_string()),
            ))
        }
    };
    let request = match Request::from_value(value) {
        Ok(request) => request,
        Err((id, error)) => return Some(Response::failure(id, error)),
    };
    let outcome = handler.handle(&request.method, request.params);
    let id = request.id?;
    Some(match outcome {
        Ok(result) => Response::success(id, result),
        Err(error) => Response::failure(Some(id), error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::MAX_LINE_BYTES;
    use serde_json::json;

    fn run_with<H: Handler>(handler: &mut H, input: &[u8]) -> Vec<Value> {
        let mut output = Vec::new();
        serve(input, &mut output, handler).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The `git` of a `hello` depends on the machine running the test; the
    /// integration tests pin it against a real repository.
    fn run(input: &[u8]) -> Vec<Value> {
        let mut responses = run_with(&mut AgentHandler::default(), input);
        for response in &mut responses {
            if let Some(result) = response.get_mut("result").and_then(Value::as_object_mut) {
                result.remove("git");
            }
        }
        responses
    }

    fn hello_result() -> Value {
        json!({"agentVersion": AGENT_VERSION, "protocolVersion": 2})
    }

    #[test]
    fn hello_returns_versions_in_camel_case() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n");
        assert_eq!(
            out,
            vec![json!({"jsonrpc":"2.0","id":1,"result":hello_result()})]
        );
    }

    #[test]
    fn hello_echoes_a_string_id_and_accepts_params() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"id\":\"a\",\"method\":\"hello\",\"params\":{}}\r\n");
        assert_eq!(
            out,
            vec![json!({"jsonrpc":"2.0","id":"a","result":hello_result()})]
        );
    }

    #[test]
    fn hello_takes_no_params_so_only_empty_ones_are_accepted() {
        for (params, ok) in [
            ("", true),
            (",\"params\":[]", true),
            (",\"params\":{}", true),
            (",\"params\":[1]", false),
            (",\"params\":{\"a\":1}", false),
        ] {
            let input = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"{params}}}\n");
            let out = run(input.as_bytes());
            assert_eq!(out[0].get("result").is_some(), ok, "{params}");
            assert_eq!(out[0]["error"]["code"] == -32602, !ok, "{params}");
        }
    }

    #[test]
    fn responses_follow_request_order() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n\
                        {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"nope\"}\n\
                        {\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"hello\"}\n");
        let ids: Vec<_> = out.iter().map(|r| r["id"].clone()).collect();
        assert_eq!(ids, vec![json!(1), json!(2), json!(3)]);
    }

    #[test]
    fn notification_gets_no_response() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"method\":\"hello\"}\n\
                        {\"jsonrpc\":\"2.0\",\"method\":\"nope\"}\n");
        assert!(out.is_empty());
    }

    #[test]
    fn unknown_method_is_32601_with_the_request_id() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"nope\"}\n");
        assert_eq!(
            out,
            vec![
                json!({"jsonrpc":"2.0","id":9,"error":{"code":-32601,"message":"method not found: nope"}})
            ]
        );
    }

    #[test]
    fn invalid_json_is_32700_with_null_id() {
        let out = run(b"{not json\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], Value::Null);
        assert_eq!(out[0]["error"]["code"], -32700);
    }

    #[test]
    fn valid_json_that_is_not_a_request_is_32600() {
        let out = run(b"[1,2]\n42\n{\"jsonrpc\":\"2.0\",\"id\":5}\n");
        let codes: Vec<_> = out.iter().map(|r| r["error"]["code"].clone()).collect();
        assert_eq!(codes, vec![json!(-32600); 3]);
        assert_eq!(out[0]["id"], Value::Null);
        assert_eq!(out[2]["id"], 5);
    }

    #[test]
    fn invalid_utf8_is_32700_and_the_next_line_is_served() {
        let out = run(b"\xff\xfe\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n");
        assert_eq!(out[0]["error"]["code"], -32700);
        assert_eq!(out[0]["id"], Value::Null);
        assert_eq!(out[1]["result"], hello_result());
    }

    #[test]
    fn oversize_line_is_32700_and_the_next_line_is_served() {
        let mut input = vec![b'x'; MAX_LINE_BYTES + 1];
        input.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n");
        let out = run(&input);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["error"]["code"], -32700);
        assert_eq!(out[0]["id"], Value::Null);
        assert_eq!(out[1]["result"], hello_result());
    }

    /// Answers `big` with a result of `size` bytes and `hello` as usual.
    struct Sized;
    impl Handler for Sized {
        fn handle(&mut self, method: &str, _params: Option<Value>) -> Result<Value, RpcError> {
            match method {
                "big" => Ok(json!("x".repeat(5000))),
                "hello" => Ok(json!({"ok": true})),
                other => Err(RpcError::method_not_found(other)),
            }
        }
    }

    #[test]
    fn a_reply_over_the_limit_is_an_error_for_that_request_and_the_session_serves_on() {
        let mut output = Vec::new();
        serve_limited(
            &b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n\
               {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"big\"}\n\
               {\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"hello\"}\n"[..],
            &mut output,
            &mut Sized,
            1000,
        )
        .unwrap();
        let out: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0]["result"], json!({"ok": true}));
        assert_eq!(out[1]["id"], 2);
        assert_eq!(out[1]["error"]["code"], -32000);
        assert_eq!(out[1]["error"]["data"]["code"], "response_too_large");
        assert_eq!(out[2]["result"], json!({"ok": true}));
    }

    #[test]
    fn eof_mid_line_answers_the_partial_line_and_returns() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"met");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["error"]["code"], -32700);
    }

    #[test]
    fn complete_final_line_without_newline_is_served() {
        let out = run(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}");
        assert_eq!(out[0]["result"], hello_result());
    }

    #[test]
    fn eof_with_no_input_returns_cleanly() {
        assert!(run(b"").is_empty());
        assert!(run(b"\n\n").is_empty());
    }

    #[test]
    fn handlers_are_pluggable_and_core_errors_keep_their_stable_code() {
        struct Failing;
        impl Handler for Failing {
            fn handle(&mut self, method: &str, _params: Option<Value>) -> Result<Value, RpcError> {
                match method {
                    "open" => Err(RpcError::from_core(
                        &evolgit_core::CoreError::NotARepository,
                    )),
                    "bad" => Err(RpcError::invalid_params("missing path")),
                    other => Err(RpcError::method_not_found(other)),
                }
            }
        }
        let out = run_with(
            &mut Failing,
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"open\"}\n\
              {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"bad\"}\n",
        );
        assert_eq!(out[0]["error"]["code"], -32000);
        assert_eq!(out[0]["error"]["data"]["code"], "not_a_repository");
        assert_eq!(out[1]["error"]["code"], -32602);
    }

    #[test]
    fn transport_write_failure_is_returned() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let input: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"hello\"}\n";
        let error = serve(input, Broken, &mut AgentHandler::default()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    }
}
