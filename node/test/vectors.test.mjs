// Every case in spec/vectors.json. `minify` is inside the package, so it is
// imported from the built file.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  signTokenRequest,
  signTransaction,
  stringToSign,
  TokenVerifier,
  Verifier,
} from "latih-snap";
import { minify, sha256 } from "../dist/string-to-sign.js";

const spec = new URL("../../spec/", import.meta.url);
const vectors = JSON.parse(readFileSync(new URL("vectors.json", spec), "utf8"));
const file = (name) => readFileSync(new URL(`keys/${name}`, spec), "utf8");
const pub = (name) => file(`${name}-public.pem`);
const secret = (name) => file(`${name}-secret.txt`);
/** `StaleTimestamp` in the vectors is `stale-timestamp` here. */
const kebab = (name) => name.replace(/(?<!^)[A-Z]/g, "-$&").toLowerCase();

/** A request with only the headers the case has. */
function headers(c, more = {}) {
  const all = { "X-Timestamp": c.timestamp, "X-Signature": c.signature, ...more };
  return Object.fromEntries(Object.entries(all).filter(([, v]) => v !== null));
}

test("the vector file has only the sections tested here", () => {
  const sections = ["minify", "signatures", "token_requests", "callbacks", "explain", "secrets"];
  assert.deepEqual(Object.keys(vectors).sort(), sections.sort());
  for (const name of sections) assert.ok(vectors[name].length, name);
});

test("minify", () => {
  for (const c of vectors.minify) {
    if (c.minified == null) {
      assert.throws(() => minify(c.body), { code: "malformed-body" }, c.name);
    } else {
      assert.equal(minify(c.body).toString(), c.minified, c.name);
      assert.equal(sha256(minify(c.body)), c.sha256, c.name);
    }
  }
});

test("signatures", () => {
  for (const c of vectors.signatures) {
    const { client_id: clientId, method, path, body, access_token: accessToken, timestamp } = c;
    const token = c.kind === "token";
    const parts = token ? { clientId } : { method, path, body, accessToken };
    assert.equal(stringToSign({ ...parts, timestamp }), c.string_to_sign, c.name);

    let ours;
    if (token) {
      ours = signTokenRequest({ clientId, privateKey: file("rsa-private.pem"), timestamp });
    } else {
      const key =
        c.kind === "symmetric"
          ? { clientSecret: secret("hmac"), accessToken }
          : { privateKey: file("rsa-private.pem") };
      ours = signTransaction({ method, path, body, timestamp, ...key });
    }
    assert.equal(ours["X-SIGNATURE"] === c.signature, c.valid, c.name);

    let result;
    if (token) {
      const verifier = new TokenVerifier({ clientId, key: pub("rsa") });
      const request = { headers: headers(c, { "X-Client-Key": clientId }) };
      result = verifier.verifyTokenRequest(request, new Date(timestamp));
    } else {
      const mode = c.kind === "symmetric" ? "hmac" : "rsa";
      const verifier = new Verifier({ mode, key: mode === "hmac" ? secret("hmac") : pub("rsa") });
      const more = accessToken ? { Authorization: `Bearer ${accessToken}` } : {};
      const request = { method, path, body: Buffer.from(body), headers: headers(c, more) };
      result = verifier.verify(request);
    }
    assert.equal(result.ok, c.valid, c.name);
  }
});

test("token requests", () => {
  for (const c of vectors.token_requests) {
    const verifier = new TokenVerifier({
      clientId: c.expected_client_id ?? c.client_id,
      key: pub("rsa"),
      nextKey: c.has_next ? pub("rsa-next") : undefined,
    });
    const request = { headers: headers(c, { "X-CLIENT-KEY": c.client_id }) };
    const result = verifier.verifyTokenRequest(request, new Date(c.now * 1000));
    assert.equal(result.ok ? result.key : result.reason, kebab(c.expect), c.name);
  }
});

test("callbacks", () => {
  for (const c of vectors.callbacks) {
    const key = c.mode === "hmac" ? secret : pub;
    const verifier = new Verifier({
      mode: c.mode,
      key: key(c.mode),
      nextKey: c.has_next ? key(`${c.mode}-next`) : undefined,
    });
    const result = verifier.verify({
      method: c.method,
      path: c.path,
      body: Buffer.from(c.body),
      headers: headers(c, { Authorization: c.authorization }),
    });
    assert.equal(result.ok ? result.callback.key : result.reason, kebab(c.expect), c.name);
    assert.equal(result.ok ? result.callback.body.toString() : null, c.matched_body, c.name);
  }
});

// The library has no `explain`. Each of its cases is still a request that the
// verifier must accept or refuse for the right reason.
test("explain cases are accepted or refused", () => {
  for (const c of vectors.explain) {
    const { client_id: clientId, method, path, body, access_token: accessToken, timestamp } = c;
    let result;
    if (c.kind === "token") {
      const verifier = new TokenVerifier({ clientId, key: pub("rsa") });
      const request = { headers: headers(c, { "X-CLIENT-KEY": clientId }) };
      result = verifier.verifyTokenRequest(request, new Date(timestamp));
    } else {
      const mode = c.key;
      const verifier = new Verifier({ mode, key: mode === "hmac" ? secret("hmac") : pub("rsa") });
      const more = accessToken ? { Authorization: `Bearer ${accessToken}` } : {};
      const request = { method, path, body: Buffer.from(body), headers: headers(c, more) };
      result = verifier.verify(request);
    }
    const expected = {
      Valid: true,
      // The sender hashed the bytes it sent, which the verifier tries first (A5).
      BodyNotMinified: true,
      MalformedBody: "malformed-body",
      SignatureNotBase64: c.signature === "" ? "missing-signature" : "bad-signature",
    }[c.expect] ?? "bad-signature";
    assert.equal(result.ok || result.reason, expected, c.name);
  }
});

test("secrets", () => {
  for (const c of vectors.secrets) {
    const make = () => new Verifier({ mode: "hmac", key: c.secret });
    if (c.expect === "Ok") assert.doesNotThrow(make, c.name);
    else assert.throws(make, { code: kebab(c.expect) }, c.name);
  }
});
