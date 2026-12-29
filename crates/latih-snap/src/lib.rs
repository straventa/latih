#![doc = include_str!("../README.md")]

mod reply;
mod sign;
mod token;

pub use latih_core::{
    Callback, KeyError, KeySlot, Request, Signed, TokenRequest, TokenVerifier, UnterminatedString,
    Verified, Verifier, VerifyError,
};
pub use reply::{ack, ack_with, reject, single_header, Reason, Reply};
pub use sign::{
    sign_token_request, sign_transaction, signed_callback, Headers, SignError, SignedCallback,
    SigningKey,
};
pub use token::{Token, TokenCache, TokenError};

/// Seconds since 1970; a time before that counts as 1970.
fn timestamp(now: std::time::SystemTime) -> String {
    let since = now
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    latih_core::jakarta_timestamp(since.as_secs())
}
