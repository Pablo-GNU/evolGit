use evolgit_core::CoreError;
use serde::Serialize;

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct IpcError {
    pub code: String,
    pub message: String,
}

impl IpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn unknown_repository() -> Self {
        Self::new("unknown_repository", "Repository is not open")
    }
}

impl From<CoreError> for IpcError {
    fn from(error: CoreError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}
