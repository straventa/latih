# Interoperability tests

[Bahasa Indonesia](interop.id.md)

Latih is compared with two things it did not write: a second mock provider, and the providers' own public SDKs.

**This is not a test against a real provider.** No request went to any provider or bank, sandbox included. A difference that the mock and Latih share, or a rule a real provider has and no document states, is not found here.

Last run on 2026-12-29, against the released `latih` 0.3.0 for macOS arm64. [CI](../.github/workflows/interop.yml) builds `latih` from the repository instead.

## Run it

```sh
interop/mock.sh   # Node 24, Go, a JDK, and PHP or docker
interop/sdk.sh    # Node 24, npm, docker, openssl
```

Both build `latih` with Cargo, unless `LATIH` names a built command. They use ports 31200 to 31299.

## A second mock provider

[`interop/mock/provider.mjs`](../interop/mock/provider.mjs) is written from public ASPI and provider pages, with a link at each rule. It reads none of Latih's code or `spec/vectors.json`. Its writer had read [contracts.md](contracts.md) and [assumptions.md](assumptions.md) before, so the code and test data are separate but both may read a page the same wrong way.

It has the access token call, create and query for dynamic QRIS, virtual account, e-wallet and transfers, and a signed callback for each, with RSA or HMAC.

| Test | Result |
|---|---|
| The example Node app takes the mock's callbacks, for four products, RSA and HMAC: paid once, repeats not credited twice, a failed payment not credited, a lost callback found by a status query | passed |
| The app refuses a forged signature, changed body, wrong path, old key, missing header and wrong amount | passed |
| The Node, Go, Java and PHP libraries, and `latih explain` (Rust), on 56 callbacks: right ones accepted; forged, changed, wrong path, old key and missing header refused | passed |
| The same requests to `latih up` and to the mock: status, response code, mandatory fields and field types | the differences below, and no others |
| Callbacks of `latih up` and of the mock: headers, mandatory fields, types; each verified by the other side | no difference |

A library checks signatures only. It accepts a repeat and a wrong amount that are signed rightly; your app must catch those.

### Differences found

| Request | Latih | Mock | Who is right |
|---|---|---|---|
| Token request with an old `X-TIMESTAMP` | `4017300` | `2007300` | Unclear. ASPI states no age limit ([A4](assumptions.md)) |
| QR without `partnerReferenceNo`, or without `amount` | `4004702` | `2004700` | ASPI marks both optional. Latih is stricter on purpose (A27) |
| `X-EXTERNAL-ID` that is not numeric | `2004700` | `4004701` | ASPI says a numeric string. Latih is more lenient on purpose (A12) |
| Create a transfer | `202`, `2021700` or `2021800` | `200`, `2001700` or `2001800` | Unclear. The ASPI sample shows 200, providers accept with 202 (A9) |
| Virtual account status with an `inquiryRequestId` that belongs to no inquiry | `4042601` | `2002600` | Unclear. ASPI does not say |

Two faults were in the mock and are fixed: a repeated reference with other details got `409 xx 01` where ASPI says `404 xx 18`, as Latih answers; and it put a bank code in the notification of a transfer inside one bank.

## The providers' own SDKs

Each SDK is fetched at a fixed version with a checked hash, without install scripts, and runs in a container with no network. Its requests cross to `latih up` through files. None of its code is in this repository.

| SDK | Version, licence | Result |
|---|---|---|
| [midtrans-client](https://github.com/Midtrans/midtrans-nodejs-client) (Node) | 1.4.3, MIT | Its token call is refused (1). With a token fetched outside it: virtual account, QRIS and e-wallet create and status accepted. It verifies Latih's three callbacks |
| [midtrans-php](https://github.com/Midtrans/midtrans-php) | commit `8ed7fc5`, MIT | Its token call is refused (1). With a token fetched outside it: the three creates accepted, but a body with a `/` in it is refused (2). It verifies Latih's three callbacks |
| [doku-nodejs-library](https://github.com/PTNUSASATUINTIARTHA-DOKU/doku-nodejs-library) | 1.0.52, ISC | With Latih's paths in place of DOKU's: token call accepted. Its HMAC signatures for virtual account and e-wallet create accepted. It verifies Latih's token request and HMAC callbacks |
| [nodejs-nicepay](https://github.com/nicepay-dev/nodejs-nicepay) | 1.2.1, MIT (`package.json` says ISC) | Token call, virtual account and QRIS create accepted, but only with the computer in Jakarta time (3). It verifies Latih's two callbacks |
| [winpay/core](https://github.com/Winpay-Integration/core-php) (PHP) | 1.0.0, commit `c107f63`, MIT | Only its signer: virtual account and QRIS create signed with it accepted. It verifies Latih's two callbacks |

For every request these SDKs signed, the Node library of Latih gives the same answer as `latih up`: it verifies the accepted ones and refuses the body it got wrong.

What does not work, and why:

1. Both Midtrans SDKs name the field `grant_type`. [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/keamanan) and [Midtrans](https://docs.midtrans.com/reference/access-token-api) say `grantType`. Latih follows them and answers `4007302`. To use these SDKs with `latih up`, get the token yourself and pass it with `withAccessToken`. We do not know what Midtrans accepts.
2. midtrans-php signs the body with `/` and sends it as `\/`, so the signature does not fit the bytes sent. Latih answers `4015400`.
3. nodejs-nicepay writes the local time and adds `+07:00`. In UTC the token request is seven hours old and Latih answers `4017300`. Set `TZ=Asia/Jakarta`.

Also seen: doku-nodejs-library has a helper, `processRequestBody`, that removes spaces inside strings too. The calls tested here do not use it.

### Not tested

- Durianpay: its official PHP library has no SNAP calls, and we found no other official one.
- Faspay: the official SNAP libraries we found are for payouts, not the QRIS and virtual account that Latih has profiles for.
- BCA: we found no official SDK. BRI is left out of Latih for now.
- The Java, Go, Python and PHP SDKs of Midtrans, DOKU and NICEPAY not listed above.
- Cancel, refund, delete and bill inquiry, in the mock and with the SDKs.
