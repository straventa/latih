# Provider callbacks (unofficial)

[Bahasa Indonesia](providers.id.md)

Latih can shape a callback the way a provider's public documents describe it. **These profiles are unofficial.** No provider made, checked or certified them, no real callback was compared, and passing is not a certification. No account is needed and Latih never calls a provider.

The documents were read on 2026-12-28.

## Use it

```sh
latih providers
latih check --provider midtrans --product va
latih check --provider all
latih up --provider midtrans
```

Or set `provider = "midtrans"` in `latih.toml`. The flag wins over the file.

- An explicit `signing` or `callback_urls` in `latih.toml` beats the profile. `latih init` leaves `signing` commented out, so the provider's signing is used; remove a line you added to get it back. When the two differ, the report says so. A `callback_urls` key may be the SNAP path or the provider's path.
- A provider without a callback for the product stops with a message and exit code 2.
- `--provider all` runs each provider that has the product and gives one line for each. Your app verifies one kind of signature, `signing` in `latih.toml` or RSA, and a provider that signs the other way is `not checked`, not failed. Exit codes are those of `check`: 1 for a failure, else 2 if something was not checked.
- In `latih up` the profile applies to callbacks to your app: when `app_url` is set, or once you set a callback address on the screen. The demo app and products without a profile get Latih's default paths and bodies.
- `check` still expects the SNAP success code, also where a provider's documents accept any 2xx or name no body (DOKU, Durianpay VA). A handler that is right for the provider can fail here for that reason, and `latih up` retries its reply too.

## What differs

"Default" means Latih's own callback: RSA, the SNAP path, and the headers `Content-Type`, `X-TIMESTAMP`, `X-SIGNATURE`, `X-PARTNER-ID`, `X-EXTERNAL-ID`, `CHANNEL-ID`. An added text field with no documented value holds `LATIH-TEST`. Added amounts, times, flags and status texts are Latih's test values. The exact bodies are in [provider.rs](../crates/latih-sandbox/src/provider.rs).

| Provider | Products | Path | Signing | Headers | Body | Retries after | Open by default | Sources |
|---|---|---|---|---|---|---|---|---|
| `bca` | va | `/openapi/v1.0/transfer-va/payment` | default (not clearly stated) | `CHANNEL-ID` 95231 | adds `channelCode`, `flagAdvise`, `referenceNo` | default | default | [docs](https://developer.bca.co.id/en/Dokumentasi) |
| `midtrans` | qris, va, ewallet | default | RSA | no `CHANNEL-ID` for qris and va | qris: `externalStoreID`, `additionalInfo.qris`; va: status in `additionalInfo`; ewallet: `userPaymentDetails` | 2, 10, 30, 90, 210 minutes | QR 15 minutes, VA 24 hours | [notification](https://docs.midtrans.com/reference/payment-notification-api), [QRIS](https://docs.midtrans.com/reference/mpm-api-qris.md), [VA](https://docs.midtrans.com/reference/virtual-account-api-bank-transfer.md) |
| `doku` | va, ewallet | default (DOKU uses the address you register) | HMAC | default | va: BRI's fields, `additionalInfo.channel`; ewallet: no times or store, more in `additionalInfo` | 30 minutes, 6 and 12 hours after the first | default | [signature](https://developers.doku.com/get-started-with-doku-api/signature-component/snap/symmetric-signature), [BRI VA](https://developers.doku.com/accept-payments/direct-api/snap/integration-guide/virtual-account/bri-virtual-account.md), [e-wallet](https://developers.doku.com/get-started-with-doku-api/notification/http-notification-sample-for-snap.md), [retry](https://developers.doku.com/get-started-with-doku-api/notification/retry-notification.md) |
| `durianpay` | qris, va | `/callback/v1.0/…` (an example: it posts to the URL in its dashboard) | RSA | default (see below) | no `originalPartnerReferenceNo` in qris; details and va status in `additionalInfo` | 2, 5, 10, 90, 210 minutes after the first | QR 1 day | [QRIS](https://docs.durianpay.id/docs/snap-qris-notify-callback-handling), [VA](https://docs.durianpay.id/docs/snap-virtual-account-notify-callback-handling), [generate QR](https://docs.durianpay.id/reference/generate-qris.md) |
| `winpay` | qris, va | default (Winpay posts VA calls to your exact address) | RSA | no `CHANNEL-ID` for va | `additionalInfo` with contract and channel; qris: no `transactionStatusDesc` | 3 attempts; the waits are Latih's | default | [QRIS](https://docs.winpay.id/en/payments/snap-api/qris), [VA](https://docs.winpay.id/en/payments/snap-api/virtual-account), [signature](https://docs.winpay.id/en/payments/snap-api/signature-callback-validation) |
| `faspay` | qris, va | default | RSA | default | `additionalInfo` with date, channel and merchant; va: `paymentRequestId` is the VA number | default | default | [QRIS](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-qris), [VA](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account.md), [signature](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/signature-snap) |
| `nicepay` | qris, va | `/api/v1.0/…` | RSA over `clientId\|X-TIMESTAMP`, not the body | `X-CLIENT-KEY`; no `X-PARTNER-ID`, `X-EXTERNAL-ID`, `CHANNEL-ID` | more in `additionalInfo` | default | QR 5 minutes | [QRIS](https://docs.nicepay.co.id/nicepay-api-snap-notification-qris), [VA](https://docs.nicepay.co.id/nicepay-api-snap-notification-virtual-account.md), [generate QR](https://docs.nicepay.co.id/nicepay-api-snap-registration-qris.md) |

Because NICEPAY's signature covers neither the body nor the path, `raw-body`, `tampered-body` and `wrong-path` are skipped for it.

## Notes for each provider

"Not confirmed" means the page was not clear enough to change what Latih sends.

- **BCA.** How it signs callbacks is not confirmed. BCA's sample has `ORIGIN`, which Latih does not send, and `Authorization`, which Latih sends with HMAC only. `flagAdvise` stays `N`, though BCA appears to send `Y` on a retry (not confirmed): test that path yourself. The QRIS notification could not be read.
- **Midtrans.** One page says virtual accounts still use the older, non-SNAP notification (not confirmed): check which one your account sends. It does not say what the retry delays count from; Latih reads them as gaps between attempts, so its later retries may come hours late. With its circuit breaker on, Midtrans skips the first attempt. `amount` (QRIS, e-wallet) and `originalPartnerReferenceNo` are optional there; Latih always sends them.
- **DOKU.** It posts to the address you register. The headers are Latih's default. The BRI VA page appears to give `CHANNEL-ID` `H2H` and an access token in `Authorization`; the e-wallet page an optional `CHANNEL-ID`, default `DH`, and no `Authorization` header, though its signature covers a token (not confirmed).
- **Durianpay.** `/callback/v1.0/…` is its example path: it posts to the URL set in the dashboard, so name yours in `callback_urls`. It appears to document only `X-SIGNATURE` and `X-TIMESTAMP` (not confirmed): do not rely on the other headers.
- **Winpay.** It posts VA callbacks to the exact address you register.
- **Faspay.** The VA body is that of a dynamic virtual account.
- **NICEPAY.** It verifies with a public key for notifications, sent by email, not the transaction API key; here that key is Latih's. Its header table appears to contradict its RSA instructions (not confirmed); Latih follows the instructions.

## Not covered

- **BRI is not done yet.** Its public pages could not be read.
- No transfer callback for any provider. No QRIS for `bca` and `doku`, no virtual account bill inquiry, and no e-wallet but for `midtrans` and `doku`.
- Only the callbacks change. The API your app calls, the access token request to your app and the answers `check` accepts stay Latih's.
- A real sandbox needs your own account with the provider. Test there before going live.
