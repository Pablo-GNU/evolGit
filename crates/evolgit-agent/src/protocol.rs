//! JSON-RPC 2.0 envelope types.

use evolgit_core::CoreError;
use evolgit_wire::error::IpcError;
use serde::Serialize;
use serde_json::Value;

pub const JSONRPC_VERSION: &str = "2.0";

pub const PARSE_ERROR: i32 = -32700;
pub const INVALID_REQUEST: i32 = -32600;
pub const METHOD_NOT_FOUND: i32 = -32601;
pub const INVALID_PARAMS: i32 = -32602;
pub const INTERNAL_ERROR: i32 = -32603;
/// Application errors use the implementation-defined range -32000..=-32099.
/// Core errors all map to this code; the slice 1 stable code string is in
/// `data.code`.
pub const CORE_ERROR: i32 = -32000;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    String(String),
}

/// A validated request. `id` is `None` for a notification.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: Option<Id>,
    pub method: String,
    pub params: Option<Value>,
}

impl Request {
    /// Validates a parsed JSON value as a JSON-RPC 2.0 request. On failure
    /// returns the id (when it could be recovered) and the error to send.
    pub fn from_value(value: Value) -> Result<Self, (Option<Id>, RpcError)> {
        let Value::Object(mut object) = value else {
            return Err((
                None,
                RpcError::invalid_request("request must be a JSON object"),
            ));
        };

        // `id: null` is not a valid request id, so it is not a notification.
        let id = match object.remove("id") {
            None => None,
            Some(Value::String(text)) => Some(Id::String(text)),
            Some(Value::Number(number)) => match number.as_i64() {
                Some(number) => Some(Id::Number(number)),
                None => return Err((None, RpcError::invalid_request("id must be an integer"))),
            },
            Some(_) => {
                return Err((
                    None,
                    RpcError::invalid_request("id must be a number or a string"),
                ))
            }
        };
        let invalid = |message: &str| Err((id.clone(), RpcError::invalid_request(message)));

        if object.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC_VERSION) {
            return invalid("jsonrpc must be \"2.0\"");
        }
        let Some(Value::String(method)) = object.remove("method") else {
            return invalid("method must be a string");
        };
        let params = object.remove("params");
        if matches!(&params, Some(value) if !value.is_object() && !value.is_array()) {
            return invalid("params must be an object or an array");
        }
        Ok(Self { id, method, params })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(PARSE_ERROR, message)
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(INVALID_REQUEST, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(METHOD_NOT_FOUND, format!("method not found: {method}"))
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, message)
    }

    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::new(INTERNAL_ERROR, message)
    }

    /// Maps a core error, carrying its stable code string in `data.code`.
    pub fn from_core(error: &CoreError) -> Self {
        Self::with_code(error.code(), error.to_string())
    }

    /// Maps a wire-level error (input limits, unknown repository) the same way.
    pub fn from_ipc(error: &IpcError) -> Self {
        Self::with_code(&error.code, error.message.clone())
    }

    fn with_code(code: &str, message: String) -> Self {
        Self {
            data: Some(serde_json::json!({ "code": code })),
            ..Self::new(CORE_ERROR, message)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Result(Value),
    Error(RpcError),
}

/// A response. A `None` id serialises as `null`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Response {
    jsonrpc: &'static str,
    id: Option<Id>,
    #[serde(flatten)]
    outcome: Outcome,
}

impl Response {
    pub fn success(id: Id, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            id: Some(id),
            outcome: Outcome::Result(result),
        }
    }

    pub fn failure(id: Option<Id>, error: RpcError) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            id,
            outcome: Outcome::Error(error),
        }
    }

    pub fn id(&self) -> Option<&Id> {
        self.id.as_ref()
    }
}

/// A message without an id: the receiver never answers it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notification<'a> {
    jsonrpc: &'static str,
    method: &'a str,
    params: Value,
}

impl<'a> Notification<'a> {
    pub fn new(method: &'a str, params: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            method,
            params,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn to_line(response: &Response) -> String {
        serde_json::to_string(response).unwrap()
    }

    #[test]
    fn success_envelope_with_numeric_id() {
        let response = Response::success(Id::Number(7), json!({"agentVersion": "0.0.0"}));
        assert_eq!(
            to_line(&response),
            r#"{"jsonrpc":"2.0","id":7,"result":{"agentVersion":"0.0.0"}}"#
        );
    }

    #[test]
    fn success_envelope_with_string_id() {
        let response = Response::success(Id::String("a-1".into()), json!(null));
        assert_eq!(
            to_line(&response),
            r#"{"jsonrpc":"2.0","id":"a-1","result":null}"#
        );
    }

    #[test]
    fn error_envelope_without_data_and_null_id() {
        let response = Response::failure(None, RpcError::parse_error("bad json"));
        assert_eq!(
            to_line(&response),
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"bad json"}}"#
        );
    }

    #[test]
    fn standard_error_codes() {
        assert_eq!(RpcError::parse_error("x").code, -32700);
        assert_eq!(RpcError::invalid_request("x").code, -32600);
        assert_eq!(RpcError::method_not_found("nope").code, -32601);
        assert_eq!(RpcError::invalid_params("x").code, -32602);
        assert_eq!(RpcError::internal_error("x").code, -32603);
    }

    #[test]
    fn method_not_found_names_the_method() {
        let error = RpcError::method_not_found("nope");
        assert_eq!(error.message, "method not found: nope");
    }

    #[test]
    fn core_error_carries_stable_code_in_data() {
        let response = Response::failure(
            Some(Id::Number(1)),
            RpcError::from_core(&CoreError::NotARepository),
        );
        let value: Value = serde_json::from_str(&to_line(&response)).unwrap();
        assert_eq!(value["error"]["code"], -32000);
        assert_eq!(value["error"]["data"]["code"], "not_a_repository");
        assert_eq!(
            value["error"]["message"],
            CoreError::NotARepository.to_string()
        );
    }

    #[test]
    fn request_with_id_params_and_method() {
        let request = Request::from_value(
            json!({"jsonrpc":"2.0","id":"x","method":"hello","params":{"a":1}}),
        )
        .unwrap();
        assert_eq!(request.id, Some(Id::String("x".into())));
        assert_eq!(request.method, "hello");
        assert_eq!(request.params, Some(json!({"a":1})));
    }

    #[test]
    fn request_without_id_is_a_notification() {
        let request =
            Request::from_value(json!({"jsonrpc":"2.0","method":"hello","params":[1]})).unwrap();
        assert_eq!(request.id, None);
    }

    #[test]
    fn invalid_requests_are_rejected_with_the_recoverable_id() {
        let cases = [
            (json!([]), None),
            (json!(42), None),
            (json!("hello"), None),
            (
                json!({"jsonrpc":"1.0","id":1,"method":"hello"}),
                Some(Id::Number(1)),
            ),
            (json!({"id":2,"method":"hello"}), Some(Id::Number(2))),
            (json!({"jsonrpc":"2.0","id":3}), Some(Id::Number(3))),
            (
                json!({"jsonrpc":"2.0","id":4,"method":5}),
                Some(Id::Number(4)),
            ),
            (json!({"jsonrpc":"2.0","id":null,"method":"hello"}), None),
            (json!({"jsonrpc":"2.0","id":1.5,"method":"hello"}), None),
            (json!({"jsonrpc":"2.0","id":[1],"method":"hello"}), None),
            (
                json!({"jsonrpc":"2.0","id":"s","method":"hello","params":3}),
                Some(Id::String("s".into())),
            ),
        ];
        for (value, expected_id) in cases {
            let (id, error) = Request::from_value(value.clone()).unwrap_err();
            assert_eq!(id, expected_id, "{value}");
            assert_eq!(error.code, -32600, "{value}");
        }
    }
}
