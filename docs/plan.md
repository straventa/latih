# Product plan

Written 2026-12-25. The rest of this page is the plan. What exists is below.

## Status

- **In this repository:** `latih init`, `check`, `explain` and `up` with its pages, the four payment types, RSA and HMAC, all 15 scenarios, the hosted sandbox as code, and libraries in Rust, Node, Go, Java and PHP.
- **Online:** the public site, https://straventa.github.io/latih/, and the command and the Rust, Node, Go and PHP libraries, as v0.2.0. PHP has a mirror repository, `straventa/latih-snap-php`.
- **Not done:** the Java library is not on Maven Central, and the hosted sandbox is not deployed. No outside security review. No `npx latih`, no Laravel example app and no provider profile for BRI (M8). The demand check has not started. The Java library and the BRI profile are in [deferred-followups.md](deferred-followups.md).

## The product in one line

Latih lets you practise Indonesian payments before going live: dynamic QRIS, virtual accounts, e-wallet and transfers, including the callbacks that go wrong. It needs no bank account.

**First user:** a backend developer whose app receives `qr-mpm-notify` and cannot trigger a duplicate, late or forged callback on demand.

**What is new is the combination:** SNAP-shaped QRIS, not tied to one provider, offline, repeatable faults, and a pass/fail result that checks whether the order was credited once. Each part already exists somewhere, so Latih must not claim to be the first SNAP sandbox or the first signature library.

**Demand is unproven.** No one has been found asking for this. The plan therefore puts the smallest useful piece in front of outside developers early.

## Products

| Product | Job | Arrives |
|---|---|---|
| `latih check` | Test a callback handler and report pass or fail | M1 |
| `latih explain` | Say why a signature is wrong | M1 |
| `latih up` | Act as the provider: token, create QR, query, callback | M2 |
| Local page | The screens of `latih up`: pay, expire, fail, repeat a callback | M2 |
| Public site | Full payment demo and signature checker in a browser, on GitHub Pages | M3 |
| Hosted sandbox | The simulator without installing anything, for apps with a public address | M3 |
| Libraries | Verify callbacks, sign requests, reuse tokens | Rust M1, then Node, Go, Java, PHP |

## Architecture

The parts and how they share one simulator are in [design.md](design.md).

- **Each library is native code**, using the platform's own crypto. No bindings to the Rust core: the job is hashing, HMAC, RSA and joining strings, and native packages install anywhere.
- **Three things keep languages in step:** every library passes `spec/vectors.json`, each example app passes `latih check`, and every library that answers callbacks passes `spec/replies.json`.
- **One version number and one release workflow** for everything. Today the workflow only makes a draft release of the command.

## Libraries

| Order | Language | Package |
|---|---|---|
| 1 | Rust | `latih-core` |
| 2 | Node and TypeScript | `latih-snap` |
| 3 | Go | `github.com/<owner>/latih/go` |
| 4 | Java 11+ | `latih-snap` on Maven Central |
| 5 | PHP | `latih-snap` on Packagist, from a mirror repository |
| Later | Python, .NET, others | when a named user asks |

PHP is included because it has the most public SNAP code of any language found.

The Rust library verifies and signs only. Every other library has the same operations: `verify`, `verifyTokenRequest`, `signTokenRequest`, `signTransaction`, `ack`, `reject`, `TokenCache`, `stringToSign`, and a test helper that builds a signed callback.

A Node handler, with the checks people forget:

```ts
app.post("/v1.0/qr/qr-mpm-notify", express.raw({ type: "*/*" }), async (req, res) => {
  const send = (r) => res.status(r.status).set(r.headers).send(r.body);
  const result = await verifier.verify({
    method: req.method, path: req.originalUrl, headers: req.headers, body: req.body,
  });
  if (!result.ok) return send(reject(result.reason));
  try {
    const paid = JSON.parse(result.callback.body.toString("utf8"));
    // One database transaction: the status is 00, the reference is known, the
    // amount and currency equal the order, and a unique key on
    // provider + originalReferenceNo allows one credit.
    await creditOnce(paid);
    send(ack());
  } catch {
    send(reject("internal"));
  }
});
```

### Verification rules

1. Take the raw bytes received, never a parsed object.
2. The developer sets RSA or HMAC. Never guess it from the request.
3. Try the received bytes, then the minified body. Return the exact bytes that matched the signature.
4. Refuse a blank secret, a key used as a secret (with or without its PEM lines), and RSA keys under 2048 bits.
5. Check the HMAC before looking up the access token.
6. Accept a current and a next key, so a provider can change keys without lost callbacks.
7. Mark `X-EXTERNAL-ID`, `X-PARTNER-ID` and `CHANNEL-ID` as unsigned. An attacker can change them on a replay, so duplicates are detected by the reference in the signed body.
8. Payment callbacks have no age limit by default, because one provider resends the same payload for hours. Token requests do have one: 5 minutes. A token request is accepted only from the client ID the verifier was built for.

An app that already credited a payment answers `2005200`. Answering `409` to a genuine retry would make the provider keep sending it.

## `latih check`

`latih init` writes test keys to `.latih/` and prints the values the app needs. The app adds two test-only routes:

- **create:** makes an unpaid order and returns `partnerReferenceNo`, `referenceNo` and `amount`
- **probe:** returns `{"credits": 1}`, the number of times the order was credited

| Scenario | Latih sends | Payment is | App must |
|---|---|---|---|
| `paid` | one valid callback | paid | reply 2005200; 1 credit |
| `raw-body` | a valid callback whose bytes change if the JSON is written again | paid | 2005200; 1 credit |
| `bad-signature` | signed with another key | unpaid | 4015200; 0 credits |
| `missing-signature` | no signature header, then an empty one | unpaid | 4xx; 0 credits |
| `tampered-body` | amount changed after signing | unpaid | 4015200; 0 credits |
| `wrong-path` | validly signed for another path | unpaid | 4015200; 0 credits |
| `wrong-amount` | valid signature, other amount | unpaid | 0 credits |
| `not-paid` | valid signature, status 06 | failed | 0 credits |
| `duplicate-same-id` | the same callback twice | paid | 2005200 twice; 1 credit |
| `duplicate-new-id` | same payment, new unsigned headers | paid | 2005200 twice; 1 credit |
| `concurrent` | five identical callbacks at once | paid | all 2xx; 1 credit |
| `reordered` | status 00, then 03 | paid | 1 credit |
| `forged-token` (M2, HMAC only) | a token the app never issued | unpaid | 4015201; 0 credits |
| `late` (M2) | query says paid before the callback | paid | 1 credit |
| `dropped` (M2) | nothing; query says paid | paid | 1 credit after the app's own reconciliation |

**How it judges**

- A rejection must be a 4xx. A crash, 404 or timeout is a failure. A different 4xx code is a warning.
- If `paid` fails, every other scenario is "not checked".
- Without the probe, credit checks are "not checked", never "passed".
- `late` and `dropped` are "not checked" when the app has no reconciliation route. The report says so.
- A failure outranks "not checked". Exit 0: all passed or skipped on purpose. Exit 1: a check failed. Exit 2: Latih could not run, or something was not checked.

```
$ latih check
  pass         paid               2005200, 1 credit
  pass         bad-signature      4015200, 0 credits
  FAIL         duplicate-new-id   expected 1 credit, got 2
               Make originalReferenceNo unique, not X-EXTERNAL-ID.
  not checked  dropped            no reconciliation route in latih.toml

1 failed, 1 not checked. Unofficial test, not an ASPI or bank result.
```

Reports also come as JSON and JUnit.

## `latih up`

One process on `127.0.0.1:8520`, with state in memory.

- **SNAP routes:** B2B token, create QR (47), query (51), and the callback it sends (52)
- **Control routes** under `/_latih`: pay, trigger a scenario, list requests and callbacks, move the clock, reset
- **Keys:** Latih creates the merchant key pair and secret. The app can register its own public key instead.
- **Signature help:** a 401 names the mistake and shows the expected string, with the token hidden
- **`latih check` starts this provider itself** when a scenario needs one, and fails clearly if the port is taken

QR content is `LATIH-TEST-<reference>`, which no wallet can pay.

## Security rules

| Risk | Rule |
|---|---|
| Used to send forged callbacks to a live system | `check` and `up` sign only with keys Latih made. Only loopback targets by default; others need `--allow-target` |
| Another web page reaching the local control routes | Check the `Host` header on every route, refuse any `Origin` but Latih's own page |
| The hosted sandbox used to attack others | Proof that the developer owns the target, limits, and an off switch; see [design.md](design.md) |
| Control routes open on a network | Any other bind address, or a public address that is not this computer, needs a token |
| Latih used to reach internal services | One outbound client: no redirects, no cloud metadata addresses, connect only to the address that was checked |
| Secrets in CI logs | Hide tokens, signatures and secrets in every report |
| A report used as payment proof | "TEST - NOT A PAYMENT" in every output |
| A stolen publishing account | Owner approval on each release, actions pinned by commit, no stored registry tokens |
| Live secrets pasted into the web page | No network calls after loading, any private key is cleared at once, nothing stored |

Before the repository goes public it needs `SECURITY.md`, a short threat model, and CI that runs formatting, lints, tests, the WASM build and a dependency check. Changes to verification code, test vectors or release workflows need the owner's review.

## Roadmap

Sizes compare the milestones with each other. They are not dates.

| Milestone | Size | Contents | Done when |
|---|---|---|---|
| **M0** Contract | S | Shared vectors, `Verifier`, better `explain`, open protocol questions settled, name and logo, CI | Core passes every vector, and each vector cites a public source or a numbered assumption |
| **M1** Test my callback | M | `latih init`, `check` and `explain`, RSA mode, 11 scenarios, one good and several broken example apps, first public release | The good app passes, each broken app fails the right scenario, and the README works on a clean machine |
| **M2** Whole payment offline | L | `latih up` with its page: QRIS, then virtual accounts, e-wallet and transfers; HMAC mode; the last 3 scenarios; container guide | A payment of each kind completes from an empty folder with no internet |
| **Demand check** | S | 20 developers contacted by the owner, listing in Indonesian open source directories | 3 outside developers ran it, and 1 kept it in CI or found a real bug |
| **M3** Public site and hosted sandbox | L | Payment demo, signature checker, Indonesian and English, Cloudflare Worker | Same answers as the binary for every vector; a hosted session completes a payment with an outside app |
| **M4** Node | M | Library, `npx latih` | Installs into an empty project and passes `check` |
| **M5** Go | S | Library and test helper | Same |
| **M6** Java | M | Library, Spring example | Same, from Maven Central |
| **M7** PHP | M | Library, Laravel example, mirror repository | Same, from Packagist |
| **M8** Providers | M | Midtrans and Durianpay profiles with their published retry times | Hours of retries replay without waiting |

- The demand check starts when M1 ships. It does not block M2 to M7, but M8 and any further language wait for it.
- If it fails, the owner decides whether to continue the remaining libraries.
- If time runs out, cut from the bottom.

## Not in scope

- Cards and gateways' own APIs outside SNAP, or typed clients for each bank, until someone asks
- Real money or payable QR codes
- Any claim of certification or approval
- Mobile libraries, which would put secrets inside apps
- Copied specification text, bank logos, or usage tracking

## Main risks

1. **No demand.** M1 is the early test.
2. **Setup puts people off.** The two test routes are extra work. Watch the first user do it before adding features.
3. **Our reading of SNAP is wrong in every language at once.** Cite sources, compare with other implementations, and ask for redacted real callbacks. None has been seen yet, and the HMAC callback form has the weakest evidence.
4. **A verification bug accepts a forged payment.** Security review before each library's first release.
5. **Maven Central may charge.** Its rules require a paid plan for artifacts that support a company's commercial product, and company branding could raise that question. Ask Sonatype before M6; the fallback is GitHub Releases.

## Steps only the owner can do

1. Choose the name and the GitHub owner. Both become permanent in Go and Java package names.
2. Check the name against the PDKI trademark register.
3. Make the repository public and turn on private security reports.
4. Do the first crates.io and npm publish by hand, then switch to publishing from CI.
5. Send every message to outside developers.
