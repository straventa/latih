# latih-snap

Verify SNAP BI payment callbacks, sign requests and reuse access tokens in Node.
No runtime dependency: it uses `node:crypto`. Unofficial, not related to ASPI or
any bank.

## Install

```sh
npm install latih-snap
```

Node 20 or newer. It is an ES module. TypeScript projects also need
`@types/node`.

## A callback handler

```js
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { ack, reject, Verifier } from "latih-snap";

// "rsa" takes the provider's public key in PEM, "hmac" the client secret.
const verifier = new Verifier({ mode: "rsa", key: readFileSync("provider_public.pem", "utf8") });

createServer(async (req, res) => {
  if (req.method !== "POST" || !req.url.startsWith("/v1.0/qr/qr-mpm-notify")) {
    return res.writeHead(404).end();
  }
  const send = (reply) => res.writeHead(reply.status, reply.headers).end(reply.body);
  try {
    const chunks = [];
    let size = 0;
    for await (const chunk of req) {
      size += chunk.length;
      if (size > 65536) return send(reject("bad-request", "52"));
      chunks.push(chunk);
    }
    const result = verifier.verify({
      method: req.method,
      path: req.url,
      headers: req.headers,
      body: Buffer.concat(chunks),
    });
    if (!result.ok) return send(reject(result.reason, "52"));
    const paid = JSON.parse(result.callback.body.toString("utf8"));
    // Yours. One database transaction: the status is 00, originalReferenceNo is
    // the one the provider returned for this order, the amount and currency
    // equal the order, and a unique key on provider + originalReferenceNo
    // allows one credit.
    await creditOnce(paid);
    send(ack("52"));
  } catch (error) {
    console.error(error.message);
    send(reject("internal", "52"));
  }
}).listen(3000);
```

With Express, take the raw body with `express.raw({ type: "*/*" })` and pass
`req.originalUrl` as the path.
[The Express guide](https://github.com/straventa/latih/blob/main/docs/guides/express.md)
goes through a whole app, step by step.

`ack` and `reject` take the service code of the callback: `52` QRIS, `25`
virtual account payment, `24` virtual account inquiry, `56` e-wallet. A transfer
notification has none; answer it with HTTP 200, for example `ack("00")`.

## The rules people forget

1. Verify the raw bytes received, never a parsed object. Then parse
   `result.callback.body`: it holds the exact bytes the signature covers.
2. Choose RSA or HMAC yourself. Never guess it from the request.
3. Pass the path with its query, exactly as received.
4. With HMAC, a right signature does not say that you issued the token. Look up
   `result.callback.accessToken` afterwards, and answer
   `reject("invalid-token", code)` for one you do not know.
5. Credit only when the status is 00 and the amount and currency equal the order.
   A provider may use one key for all its merchants, so a right signature does
   not say that a callback is about your order. Match `originalReferenceNo` to the
   one the provider returned for that order, not only your own reference.
6. Find duplicates by the reference in the signed body. No signature covers
   `X-EXTERNAL-ID`, `X-PARTNER-ID` or `CHANNEL-ID`
   (`result.callback.unsigned`), so an attacker can change them on a replay.
7. A repeated callback for a paid order is answered with success. An error makes
   the provider send it again.
8. A callback has no age limit: a provider may resend it for hours. Its
   `X-TIMESTAMP` must still have the SNAP form, such as
   `2026-01-15T10:00:00+07:00`, or it is refused as `malformed-timestamp`.
9. To change keys without lost callbacks, set `nextKey`. `result.callback.key`
   says `next` once the provider uses it.

## A provider that asks you for a token

```js
import { TokenVerifier } from "latih-snap";

const tokens = new TokenVerifier({ clientId, key: providerPublicKey });
const result = tokens.verifyTokenRequest({ headers: req.headers });
// Refuse with reject(result.reason, "73"). It allows 5 minutes of clock difference.
```

## Calls to the provider

```js
import { signTokenRequest, signTransaction, TokenCache } from "latih-snap";

// Refreshes a minute early and makes one request for many callers. If that
// fails, the old token is given while it lasts. There is no
// HTTP client inside: you make the request, with a time limit.
const cache = new TokenCache(async () => {
  const response = await fetch(`${base}/v1.0/access-token/b2b`, {
    method: "POST",
    headers: signTokenRequest({ clientId, privateKey }),
    body: '{"grantType":"client_credentials"}',
    signal: AbortSignal.timeout(5000),
  });
  return response.json(); // { accessToken, expiresIn }
});

const path = "/v1.0/qr/qr-mpm-query";
const body = JSON.stringify({ originalReferenceNo, serviceCode: "47" });
const accessToken = await cache.get();
const headers = signTransaction({ method: "POST", path, body, clientSecret, accessToken });
// Add X-PARTNER-ID, X-EXTERNAL-ID and CHANNEL-ID, then send `body` as it is.
// If the provider answers 401 with case 01, call cache.forget(accessToken).
```

For RSA without a token, pass `privateKey` in place of `clientSecret` and
`accessToken`. `stringToSign` gives the string alone, to compare with a
provider's.

## Tests

`signedCallback` builds a callback that `verify` accepts:

```js
import { signedCallback, Verifier } from "latih-snap";

const request = signedCallback({
  clientSecret: "test-only-secret",
  accessToken: "test-token",
  path: "/v1.0/qr/qr-mpm-notify",
  body: { latestTransactionStatus: "00" },
});
// { method, path, headers, body }, with the body as bytes
new Verifier({ mode: "hmac", key: "test-only-secret" }).verify(request).ok; // true
```

## Errors

A refused request gives `{ ok: false, reason }` and never throws. A key, secret
or setting that cannot be used throws a `LatihError` with a `code`. Neither
holds a key, secret, token or body.

## The example and the checks

[`example/server.mjs`](https://github.com/straventa/latih/blob/main/node/example/server.mjs)
receives QRIS and virtual account callbacks and has the test routes `latih check`
needs. In a clone of the repository:

```sh
node/check.sh            # tests, the package, and `latih check` in RSA and HMAC
```
