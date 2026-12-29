# latih-snap

SNAP BI for Rust apps: verify callbacks, answer them, sign requests and reuse access tokens. There is no HTTP client and no web framework inside, so it fits the ones you have.

**Unofficial, not related to ASPI or any bank.** No provider or bank has checked it.

```sh
cargo add latih-snap --git https://github.com/straventa/latih
cargo add serde_json
```

It is newer than release 0.2.0 and not on crates.io yet, so take it from the repository.

## Receive a callback, call the provider

A QRIS payment notification (service code 52) and a new QR. `send` stands for your HTTP client, blocking and with a time limit, and `credit_once` for your database.

```rust,no_run
use latih_snap::*;
use serde_json::{json, Value};
use std::{error::Error, time::{Duration, SystemTime}};

type Failure = Box<dyn Error + Send + Sync>;

/// Your HTTP client: POST `body` with these headers, give the body of the answer.
fn send(path: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Vec<u8>, Failure> {
    todo!()
}

/// Build it once, and share it.
fn token_cache(client_id: String, private_key: String) -> TokenCache {
    TokenCache::new(move || {
        let headers = sign_token_request(&client_id, &private_key, SystemTime::now())?;
        let headers: Vec<_> = headers.iter().collect();
        let body = br#"{"grantType":"client_credentials"}"#;
        let answer: Value = serde_json::from_slice(&send("/v1.0/access-token/b2b", &headers, body)?)?;
        let value = answer["accessToken"].as_str().ok_or("no accessToken")?.to_owned();
        // SNAP writes the seconds as text: "900".
        let seconds = answer["expiresIn"].as_str().ok_or("no expiresIn")?.parse()?;
        Ok(Token { value, lifetime: Duration::from_secs(seconds) })
    })
}

/// In async code, use `tokens.get().await` and an async `send`.
fn create_qris(
    tokens: &TokenCache, client_id: &str, client_secret: &str, order: &str, external_id: &str,
) -> Result<Value, Failure> {
    let path = "/v1.0/qr/qr-mpm-generate";
    let body = json!({
        "partnerReferenceNo": order,
        "amount": { "value": "10000.00", "currency": "IDR" },
        "merchantId": "EXAMPLE",
    })
    .to_string();
    let access_token = tokens.get_blocking()?;
    let request = Request { method: "POST", path, body: body.as_bytes() };
    let key = SigningKey::Hmac { client_secret, access_token: &access_token };
    let signed = sign_transaction(&request, key, SystemTime::now())?;
    let mut headers: Vec<_> = signed.iter().collect();
    headers.extend([
        ("X-PARTNER-ID", client_id),
        ("X-EXTERNAL-ID", external_id), // a new number for each request
        ("CHANNEL-ID", "95221"),
    ]);
    let answer: Value = serde_json::from_slice(&send(path, &headers, body.as_bytes())?)?;
    if answer["responseCode"] == "4014701" {
        tokens.forget(&access_token); // the next call asks for a new one
    }
    Ok(answer)
}

/// `path` holds the query too. With axum or actix, `headers` is
/// `map.iter().map(|(n, v)| (n.as_str(), v.as_bytes())).collect::<Vec<_>>()`.
fn on_qris_paid(verifier: &Verifier, path: &str, headers: &[(&str, &[u8])], body: &[u8]) -> Reply {
    match check(verifier, path, headers, body) {
        Ok(()) => ack("52"),
        Err(reason) => reject("52", reason),
    }
}

fn check(
    verifier: &Verifier, path: &str, headers: &[(&str, &[u8])], body: &[u8],
) -> Result<(), Reason> {
    let header = |name| single_header(headers.iter().copied(), name);
    let verified = verifier.verify(&Callback {
        method: "POST",
        path,
        timestamp: header("X-TIMESTAMP")?,
        signature: header("X-SIGNATURE")?,
        authorization: header("Authorization")?,
        body,
    })?;
    // With HMAC, first check that you issued `verified.access_token`.
    let paid: Value = serde_json::from_slice(&verified.body).map_err(|_| Reason::MalformedBody)?;
    credit_once(&paid)
}

/// One database transaction: status 00, originalReferenceNo is the provider's for
/// this order, amount and currency are equal, and a unique key allows one credit.
fn credit_once(paid: &Value) -> Result<(), Reason> {
    todo!()
}
```

Make the verifier once, at start: `Verifier::rsa(provider_public_pem, None)` or `Verifier::hmac(client_secret, None)`. The second argument is the next key, for when the provider changes keys.

With axum, a reply is `(StatusCode::from_u16(reply.status).unwrap(), reply.headers, reply.body)`. In a nested router, take the path from `OriginalUri`.

## Test your handler

`signed_callback` builds a callback signed as a provider would.

```rust
use latih_snap::*;
use std::time::SystemTime;

let body = br#"{"originalReferenceNo":"1","latestTransactionStatus":"00"}"#;
let key = SigningKey::Hmac { client_secret: "test-only-secret", access_token: "test-token" };
let call = signed_callback("/v1.0/qr/qr-mpm-notify", body, key, SystemTime::now())?;
let verifier = Verifier::hmac("test-only-secret", None)?;
assert!(verifier.verify(&call.callback()).is_ok());
# Ok::<(), Box<dyn std::error::Error>>(())
```

[`examples/app.rs`](https://github.com/straventa/latih/blob/main/crates/latih-snap/examples/app.rs) is a whole app for QRIS and e-wallet that passes `latih check`.

## The token cache

- `fetch` runs on a thread of its own, so it may block, also under an async runtime. Give its request a time limit. It is waited for 30 seconds, but the thread cannot be stopped.
- With an async HTTP client, take `let runtime = tokio::runtime::Handle::current();` in `main` and call `runtime.block_on(...)` inside `fetch`. The runtime must keep running, as it does in a server.
- One cache serves one process, so two servers hold two tokens.
- A computer that slept may be given a dead token. The provider answers 401, case 01: call `forget`.
- It does not build for `wasm32-unknown-unknown`, which has no threads.

## Rules people forget

- Pass the raw bytes received, then parse `Verified::body`, the exact bytes that matched.
- You choose RSA or HMAC. Never pick it from what the request carries.
- `X-PARTNER-ID`, `X-EXTERNAL-ID` and `CHANNEL-ID` are not signed: find repeats by the reference in the signed body.
- A payment already credited gets a success answer, or the provider keeps sending it.
- A right signature does not say which merchant a callback is for. Match `originalReferenceNo` to the one the provider returned for that order.
- Check the status and the amount before you credit. Some documents mark `amount` optional ([Midtrans, e-wallet](https://docs.midtrans.com/reference/payment-notification-api)): without it, ask the provider for the status.
