import assert from "node:assert/strict";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { test } from "node:test";
import { inspect } from "node:util";

import {
  ack,
  reject,
  signedCallback,
  signTransaction,
  TokenVerifier,
  Verifier,
} from "latih-snap";

const pair = (bits) =>
  generateKeyPairSync("rsa", {
    modulusLength: bits,
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
  });
const rsa = pair(2048);
const secret = "test-only-secret";
const verifier = new Verifier({ mode: "hmac", key: secret });
const good = () =>
  signedCallback({
    clientSecret: secret,
    accessToken: "token-1",
    path: "/v1.0/qr/qr-mpm-notify",
    body: { amount: 1 },
  });
const reason = (request) => {
  const result = verifier.verify(request);
  return result.ok ? "ok" : result.reason;
};

test("the test helper builds callbacks that verify, in both modes", () => {
  assert.equal(reason(good()), "ok");
  const path = "/notify?a=1";
  const signed = signedCallback({ privateKey: rsa.privateKey, path, body: '{ "a": 1 }' });
  const result = new Verifier({ mode: "rsa", key: rsa.publicKey }).verify(signed);
  // The signature covers the minified body, so that is what comes back.
  assert.equal(result.callback.body.toString(), '{"a":1}');
  assert.equal(result.callback.unsigned.partnerId, "latih-test");
});

test("header names in any case, and a Fetch Headers", () => {
  const request = good();
  const upper = Object.fromEntries(
    Object.entries(request.headers).map(([name, value]) => [name.toUpperCase(), value]),
  );
  assert.equal(reason({ ...request, headers: upper }), "ok");
  assert.equal(reason({ ...request, headers: new Headers(request.headers) }), "ok");
});

test("a repeated signature header is refused, however it arrives", () => {
  const request = good();
  const signature = request.headers["x-signature"];
  const twice = new Headers(request.headers);
  twice.append("X-Signature", signature);
  for (const headers of [
    { ...request.headers, "x-signature": [signature, signature] },
    { ...request.headers, "X-Signature": signature },
    { ...request.headers, "x-signature": `${signature}, ${signature}` },
    twice,
  ]) {
    assert.equal(reason({ ...request, headers }), "repeated-header");
  }
  const tokens = new TokenVerifier({ clientId: "c", key: rsa.publicKey });
  const headers = { "x-signature": ["a", "b"] };
  assert.equal(tokens.verifyTokenRequest({ headers }).reason, "repeated-header");
});

test("malformed input gives a reason and never throws", () => {
  const request = good();
  for (const [bad, expected] of [
    [undefined, "malformed-request"],
    [null, "malformed-request"],
    [{}, "malformed-request"],
    [{ ...request, body: { amount: 1 } }, "malformed-request"],
    [{ ...request, body: "text" }, "malformed-request"],
    [{ ...request, body: undefined }, "malformed-request"],
    [{ ...request, path: 1 }, "malformed-request"],
    [{ ...request, headers: null }, "malformed-request"],
    [{ ...request, headers: {} }, "missing-signature"],
    [{ ...request, headers: { "x-signature": 7 } }, "malformed-request"],
    [{ ...request, headers: { "x-signature": "  " } }, "missing-signature"],
    [{ ...request, body: Buffer.from('{"a":"') }, "malformed-body"],
    [{ ...request, body: Buffer.from([0xff, 0xfe, 0x00]) }, "bad-signature"],
  ]) {
    assert.equal(reason(bad), expected);
  }
  // Not exact base64: a lenient decoder would read the right bytes out of these.
  const signature = request.headers["x-signature"];
  for (const changed of [`${signature}!`, ` ${signature}`, signature.replace(/=+$/, "")]) {
    const headers = { ...request.headers, "x-signature": changed };
    assert.equal(reason({ ...request, headers }), "bad-signature", changed);
  }
  for (let i = 0; i < 2000; i++) {
    const text = randomBytes(i % 40).toString("latin1");
    // A good time in every other round, to reach the checks after it.
    const time = i % 2 ? text : "2026-01-15T10:00:00+07:00";
    const headers = { "x-signature": text, "x-timestamp": time, authorization: text };
    assert.equal(verifier.verify({ method: text, path: text, headers, body: randomBytes(i % 60) }).ok, false);
  }
  const tokens = new TokenVerifier({ clientId: "c", key: rsa.publicKey });
  assert.equal(tokens.verifyTokenRequest(undefined).reason, "malformed-request");
  const headers = { "x-signature": "AAAA", "x-timestamp": "2026-01-15T10:00:00Z", "x-client-key": "c" };
  assert.equal(tokens.verifyTokenRequest({ headers }, new Date(NaN)).reason, "stale-timestamp");
});

test("unusable keys are refused without being quoted", () => {
  const small = pair(1024);
  const curve = generateKeyPairSync("ec", {
    namedCurve: "P-256",
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
  });
  const make = (key) => () => new Verifier({ mode: "rsa", key });
  assert.throws(make(small.publicKey), { code: "key-too-short" });
  for (const key of [rsa.privateKey, curve.publicKey, "", undefined, "-----BEGIN PUBLIC KEY-----\nAAAA"]) {
    assert.throws(make(key), { code: "bad-public-key" });
  }
  assert.throws(make(rsa.publicKey.replace("A", "!").slice(0, 100)), (error) => {
    return error.code === "bad-public-key" && !inspect(error).includes("MII");
  });
  assert.throws(() => new Verifier({ mode: "hmac", key: secret, nextKey: " " }), { code: "blank-secret" });
  const sign = (key) => () => signTransaction({ method: "GET", path: "/", body: "", ...key });
  assert.throws(sign({ privateKey: small.privateKey }), { code: "key-too-short" });
  assert.throws(sign({ privateKey: rsa.publicKey }), { code: "bad-private-key" });
  assert.throws(sign({ clientSecret: rsa.publicKey, accessToken: "t" }), { code: "secret-is-pem" });
  assert.throws(sign({ clientSecret: secret }), { code: "no-access-token" });
  assert.throws(() => new TokenVerifier({ clientId: "", key: rsa.publicKey }), { code: "no-client-id" });
});

test("logs show no secret, token or signature", () => {
  const request = good();
  const result = verifier.verify(request);
  assert.equal(result.callback.accessToken, "token-1");
  const shown = inspect([verifier, result], { depth: 9, showHidden: false });
  for (const hidden of [secret, "token-1", request.headers["x-signature"]]) {
    assert.ok(!shown.includes(hidden), hidden);
  }
});

test("replies have the SNAP status and code", () => {
  const code = (reply) => [reply.status, JSON.parse(reply.body).responseCode];
  assert.deepEqual(code(ack("52")), [200, "2005200"]);
  assert.deepEqual(code(reject("bad-signature", "52")), [401, "4015200"]);
  assert.deepEqual(code(reject("missing-signature", "25")), [400, "4002502"]);
  assert.deepEqual(code(reject("invalid-token", "56")), [401, "4015601"]);
  assert.deepEqual(code(reject("invalid-amount", "25")), [404, "4042513"]);
  assert.deepEqual(code(reject("internal", "24")), [500, "5002400"]);
  assert.deepEqual(code(reject("internal", "56")), [500, "5005600"]);
  assert.deepEqual(code(reject("repeated-header", "56")), [400, "4005601"]);
  assert.deepEqual(code(reject("not-found", "24")), [404, "4042412"]);
  assert.deepEqual(code(reject("not-found", "25")), [404, "4042512"]);
  assert.deepEqual(code(reject("not-found", "56")), [404, "4045601"]);
  assert.equal(JSON.parse(ack("73", { accessToken: "a" }).body).accessToken, "a");
  assert.match(ack("52").headers["X-TIMESTAMP"], /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\+07:00$/);
  assert.throws(() => reject("internal"), { code: "bad-service-code" });
});

test("a callback time that is not in the SNAP form is refused, at any age", () => {
  const at = (timestamp) =>
    reason(
      signedCallback({ clientSecret: secret, accessToken: "token-1", path: "/n", body: "{}", timestamp }),
    );
  for (const timestamp of ["yesterday", "2026-01-15 10:00:00+07:00", "2026-02-30T10:00:00Z"]) {
    assert.equal(at(timestamp), "malformed-timestamp", timestamp);
  }
  assert.equal(at("2001-01-01T00:00:00.5Z"), "ok");
});

test("fields never replace the response code or message", () => {
  const fields = { responseCode: "5002500", responseMessage: "no", virtualAccountData: { a: 1 } };
  assert.deepEqual(JSON.parse(ack("25", fields).body), {
    responseCode: "2002500",
    responseMessage: "Successful",
    virtualAccountData: { a: 1 },
  });
});

test("a key without its padding, and a secret of quotes only, are refused", () => {
  const bare = pair(4096).publicKey.replace(/-----[^-]+-----|\s/g, "");
  assert.match(bare, /=$/);
  const make = (key) => () => new Verifier({ mode: "hmac", key });
  assert.throws(make(bare.replace(/=+$/, "")), { code: "secret-is-pem" });
  assert.throws(make('""'), { code: "blank-secret" });
});
