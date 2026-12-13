//! The codec lives in `evolgit-wire`; tests decode raw paths with it.

#[cfg(unix)]
pub(super) use evolgit_wire::base64::decode;
