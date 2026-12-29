# latih-core

SNAP BI signatures in Rust: build the string to sign, sign it, verify it, and explain a wrong one. No file or network access, so it also runs in a browser.

**Unofficial, not related to ASPI or any bank.**

To receive callbacks and sign requests in an app, use [`latih-snap`](https://github.com/straventa/latih/tree/main/crates/latih-snap), which is built on this crate.

```sh
cargo add latih-core
```

## Verify a callback

```rust,no_run
use latih_core::{Callback, VerifyError, Verifier};

fn verify(public_key_pem: &str, body: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    // Build the verifier once. `Verifier::hmac` takes the client secret.
    let verifier = Verifier::rsa(public_key_pem, None)?;
    let verified = verifier.verify(&Callback {
        method: "POST",
        path: "/v1.0/qr/qr-mpm-notify",
        timestamp: Some("2026-01-15T10:00:00+07:00"), // X-TIMESTAMP
        signature: Some("..."),                       // X-SIGNATURE
        authorization: None,                          // for HMAC
        body,
    })?;
    // Parse these bytes, not the received ones.
    Ok(verified.body)
}
```

## Rules people forget

- A right signature does not say which merchant a callback is for: a provider may use one key for all of them. Match `originalReferenceNo` to the one the provider returned for that order, not only your own reference.
- A provider resends callbacks. Credit an order once.
- With HMAC, check that you issued `access_token` and that it has not expired.
- Refuse a request that carries `X-SIGNATURE`, `X-TIMESTAMP` or `Authorization` more than once. The library takes one value of each.
- `sign_rsa` is for test keys only, unless the `getrandom` feature is on: without it, signing is not blinded against timing attacks. [`latih-snap`](https://github.com/straventa/latih/tree/main/crates/latih-snap) turns it on.

The choices the SNAP standard leaves open are listed in [docs/assumptions.md](https://github.com/straventa/latih/blob/main/docs/assumptions.md).
