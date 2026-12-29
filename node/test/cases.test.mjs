// Cases every Latih library is tested with, beyond the shared vectors.
import assert from "node:assert/strict";
import { createHmac, generateKeyPairSync, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  ack,
  LatihError,
  reject,
  signedCallback,
  signTokenRequest,
  signTransaction,
  stringToSign,
  TokenCache,
  TokenVerifier,
  Verifier,
} from "latih-snap";

const file = (name) => readFileSync(new URL(`../../spec/keys/${name}`, import.meta.url), "utf8");
const privateKey = file("rsa-private.pem");
const publicKey = file("rsa-public.pem");
const clientSecret = file("hmac-secret.txt");
const hmac = new Verifier({ mode: "hmac", key: clientSecret });
const rsa = new Verifier({ mode: "rsa", key: publicKey });
const timestamp = "2026-01-15T10:00:00+07:00";
const modes = [
  [hmac, { clientSecret, accessToken: "tok" }],
  [rsa, { privateKey }],
];

/** A signed request; `body` may be replaced afterwards. */
function signed(key, body = '{"a":1}', path = "/notify?x=1&y=2") {
  const headers = signTransaction({ method: "POST", path, body, timestamp, ...key });
  return { method: "POST", path, headers, body: Buffer.from(body) };
}

const outcome = (verifier, request) => {
  const result = verifier.verify(request);
  return result.ok ? "ok" : result.reason;
};

test("unicode, escapes and big numbers are signed byte for byte", () => {
  const small =
    '{"":"","name":"Budi é 漢 🎉","note":"a \\"b\\" \\\\ \\u00e9 \\/ {  }","amount":12345678901234567890.00,"n":1E400}';
  const spaced = `{\r\n\t${small.slice(1, -1)}\n} `;
  for (const [verifier, key] of modes) {
    const request = signed(key, small);
    const result = verifier.verify({ ...request, body: Buffer.from(spaced) });
    assert.equal(result.callback.body.toString(), small);
    // The same JSON value, written another way.
    for (const [from, to] of [
      ["890.00", "890.0"],
      ["\\u00e9", "é"],
      ["\\/", "/"],
      ["1E400", "1e400"],
      ["{  }", "{ }"],
    ]) {
      const body = Buffer.from(small.replace(from, to));
      assert.equal(outcome(verifier, { ...request, body }), "bad-signature", to);
    }
  }
});

test("an empty body and a large one", () => {
  const large = `{"a":[${"1,".repeat(1 << 18)}1]}`;
  for (const [verifier, key] of modes) {
    assert.equal(outcome(verifier, signed(key, "")), "ok");
    assert.equal(outcome(verifier, { ...signed(key, ""), body: Buffer.from(" \r\n") }), "ok");
    assert.equal(outcome(verifier, { ...signed(key, ""), body: Buffer.from("{}") }), "bad-signature");
    const body = Buffer.from(large.replaceAll(",", ", "));
    assert.equal(outcome(verifier, { ...signed(key, large), body }), "ok");
  }
});

test("the path and the method are signed exactly as received", () => {
  for (const [verifier, key] of modes) {
    const request = signed(key);
    for (const path of [
      "/notify",
      "/notify?y=2&x=1",
      "/notify/?x=1&y=2",
      "//notify?x=1&y=2",
      "/./notify?x=1&y=2",
      "/a/../notify?x=1&y=2",
      "/%6Eotify?x=1&y=2",
      "/NOTIFY?x=1&y=2",
      "/notify?x=1&y=2#f",
      "http://localhost/notify?x=1&y=2",
    ]) {
      assert.equal(outcome(verifier, { ...request, path }), "bad-signature", path);
    }
    assert.equal(outcome(verifier, { ...request, method: "post" }), "bad-signature");
  }
});

test("a signature of another algorithm is refused", () => {
  const text = (accessToken) =>
    stringToSign({ method: "POST", path: "/notify?x=1&y=2", body: '{"a":1}', accessToken, timestamp });
  const request = signed(modes[0][1]);
  const hmacWith = (hash, encoding) => createHmac(hash, clientSecret).update(text("tok")).digest(encoding);
  const rsaWith = (hash, string) => sign(hash, Buffer.from(string), privateKey).toString("base64");
  for (const [verifier, signature] of [
    [hmac, hmacWith("sha256", "base64")],
    [hmac, hmacWith("sha512", "hex")],
    [hmac, rsaWith("sha256", text("tok"))],
    [rsa, rsaWith("sha512", text(undefined))],
    [rsa, createHmac("sha512", publicKey).update(text(undefined)).digest("base64")],
  ]) {
    const headers = { ...request.headers, "X-SIGNATURE": signature };
    assert.equal(outcome(verifier, { ...request, headers }), "bad-signature", signature);
  }
});

test("base64 written another way is refused", () => {
  for (const [verifier, key] of modes) {
    const request = signed(key);
    const right = request.headers["X-SIGNATURE"];
    for (const signature of [
      right.replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", ""),
      `${right}\n`,
      `${right.slice(0, 8)} ${right.slice(8)}`,
      right.slice(0, -4),
      `${right}AAAA`,
      `${right}${right}`,
    ]) {
      const headers = { ...request.headers, "X-SIGNATURE": signature };
      assert.equal(outcome(verifier, { ...request, headers }), "bad-signature", signature);
    }
  }
});

test("the Authorization header", () => {
  const request = signed(modes[0][1]);
  const withAuthorization = (Authorization) =>
    outcome(hmac, { ...request, headers: { ...request.headers, Authorization } });
  assert.equal(withAuthorization("bearer tok"), "ok");
  assert.equal(withAuthorization("BEARER  tok"), "ok");
  for (const value of ["", "  ", "Bearer", "Bearer   ", "Bearertok", "Basic tok", "xBearer tok", "Basic Bearer tok", "tok", "Bearer a:tok", "Bearer :tok"]) {
    assert.equal(withAuthorization(value), "missing-token", value);
  }
  assert.equal(withAuthorization("Bearer tok2"), "bad-signature");
});

test("every header that is read may be there only once", () => {
  const request = signed(modes[0][1]);
  for (const name of ["X-TIMESTAMP", "Authorization"]) {
    const headers = { ...request.headers, [name.toLowerCase()]: request.headers[name] };
    assert.equal(outcome(hmac, { ...request, headers }), "repeated-header", name);
  }
  const tokens = new TokenVerifier({ clientId: "c", key: publicKey });
  const good = signTokenRequest({ clientId: "c", privateKey, timestamp });
  for (const name of ["X-SIGNATURE", "X-TIMESTAMP", "X-CLIENT-KEY"]) {
    const headers = { ...good, [name.toLowerCase()]: good[name] };
    assert.equal(tokens.verifyTokenRequest({ headers }).reason, "repeated-header", name);
  }
});

test("a token request: the offset counts, and the client ID is exact", () => {
  const tokens = new TokenVerifier({ clientId: "client-1", key: publicKey });
  const now = new Date("2026-01-15T03:00:00Z");
  const at = (timestamp, clientId = "client-1") => {
    const headers = signTokenRequest({ clientId, privateKey, timestamp });
    const result = tokens.verifyTokenRequest({ headers }, now);
    return result.ok ? "ok" : result.reason;
  };
  for (const time of [
    "2026-01-15T03:00:00Z",
    "2026-01-14T22:00:00-05:00",
    "2026-01-15T08:30:00+05:30",
    "2026-01-15T10:00:00.999999999+07:00",
    "2026-01-15T03:05:00-00:00",
    "2026-01-15T10:04:59+07:00",
    // The last hour, minute and second, and the last offset.
    "2026-01-14T23:59:59-03:00",
    "2026-01-16T02:59:00+23:59",
    "2026-01-14T03:01:00-23:59",
  ]) {
    assert.equal(at(time), "ok", time);
  }
  // Right if the sign of the offset were read the other way.
  assert.equal(at("2026-01-14T20:00:00+07:00"), "stale-timestamp");
  assert.equal(at("2026-01-15T08:00:00-05:00"), "stale-timestamp");
  assert.equal(at("2026-01-15T10:05:01+07:00"), "stale-timestamp");
  for (const time of [
    "2026-01-15",
    "2026-01-15t03:00:00Z",
    "2026-01-15T03:00:00z",
    "2026-01-15T10:00:00+0700",
    "2026-01-15T10:00:00+07",
    "2026-01-15T10:00:00.+07:00",
    "2026-01-15T10:00:00,5+07:00",
    "2026-01-15T10:00:00+07:00 ",
    " 2026-01-15T10:00:00+07:00",
    "2026-01-15T10:00:00+24:00",
    "2026-01-15T10:00:00+07:60",
    "2026-13-15T03:00:00Z",
    "2026-01-00T03:00:00Z",
    "2026-04-31T03:00:00Z",
    "2026-02-29T03:00:00Z",
    "2100-02-29T03:00:00Z",
    "2026-01-15T24:00:00Z",
    "2026-01-15T03:60:00Z",
    "2026-01-15T03:00:60Z",
    "2026-01-15T3:00:00Z",
    "+2026-01-15T03:00:00Z",
    "２０２６-01-15T03:00:00Z",
  ]) {
    assert.equal(at(time), "malformed-timestamp", time);
  }
  for (const clientId of ["CLIENT-1", "client-1 ", "client-10", "client"]) {
    assert.equal(at("2026-01-15T03:00:00Z", clientId), "wrong-client-id", clientId);
  }
});

test("keys that are just too short, or of another kind", () => {
  const made = (type, options) =>
    generateKeyPairSync(type, {
      ...options,
      publicKeyEncoding: { type: "spki", format: "pem" },
      privateKeyEncoding: { type: "pkcs8", format: "pem" },
    });
  const short = made("rsa", { modulusLength: 2047 });
  const curve = made("ec", { namedCurve: "P-256" });
  const pss = made("rsa-pss", { modulusLength: 2048 });
  const verifier = (key, nextKey) => () => new Verifier({ mode: "rsa", key, nextKey });
  assert.throws(verifier(short.publicKey), { code: "key-too-short" });
  assert.throws(verifier(publicKey, short.publicKey), { code: "key-too-short" });
  assert.throws(verifier(publicKey, curve.publicKey), { code: "bad-public-key" });
  assert.throws(verifier(pss.publicKey), { code: "bad-public-key" });
  const pkcs1 = publicKey.replaceAll("PUBLIC KEY", "RSA PUBLIC KEY");
  assert.throws(verifier(pkcs1), { code: "bad-public-key" });
  assert.throws(() => new TokenVerifier({ clientId: "c", key: publicKey, nextKey: "no" }), {
    code: "bad-public-key",
  });
  const signWith = (key) => () => signTokenRequest({ clientId: "c", privateKey: key });
  assert.throws(signWith(short.privateKey), { code: "key-too-short" });
  assert.throws(signWith(curve.privateKey), { code: "bad-private-key" });
});

test("fields do not replace the code of a refusal or a success, whatever the order", () => {
  const body = JSON.parse(ack("52", { a: "é", responseCode: "x" }).body);
  assert.deepEqual(body, { a: "é", responseCode: "2005200", responseMessage: "Successful" });
  for (const service of ["5", "520", "5a", ' 52', '5"', ""]) {
    assert.throws(() => ack(service), { code: "bad-service-code" }, service);
    assert.throws(() => reject("internal", service), { code: "bad-service-code" }, service);
  }
});

test("headers kept in a Map or left undefined, and requests of the wrong types", () => {
  const request = signed(modes[0][1]);
  const map = new Map(Object.entries(request.headers).map(([k, v]) => [k.toLowerCase(), v]));
  assert.equal(outcome(hmac, { ...request, headers: map }), "ok");
  assert.equal(outcome(hmac, { ...request, headers: new Map() }), "missing-signature");
  assert.equal(outcome(hmac, { ...request, headers: new Headers() }), "missing-signature");
  const headers = { ...request.headers, "x-signature": undefined };
  assert.equal(outcome(hmac, { ...request, headers }), "ok");
  assert.equal(outcome(hmac, { ...request, method: 1 }), "malformed-request");
  // A fault in the caller's own code is not turned into a refusal.
  const broken = { get: () => assert.fail("broken") };
  assert.throws(() => hmac.verify({ ...request, headers: broken }), /broken/);
});

test("a secret that only looks a little like a key is a secret", () => {
  for (const key of ["MAMCAQE=", "MAYCAQEEAQE=", "MAEC", "MAA=", "===="]) {
    assert.ok(new Verifier({ mode: "hmac", key }), key);
  }
});

test("options that are not what the types say", () => {
  assert.throws(() => new Verifier({ mode: "HMAC", key: clientSecret }), /mode is "rsa" or "hmac"/);
  for (const key of [undefined, null, 7, Buffer.from("x")]) {
    assert.throws(() => new Verifier({ mode: "hmac", key }), { code: "blank-secret" });
  }
  for (const accessToken of ["", "  "]) {
    const sign = () => signTransaction({ method: "GET", path: "/", body: "", clientSecret, accessToken });
    assert.throws(sign, { code: "no-access-token" });
  }
  // White space before the PEM line is no fault.
  assert.ok(new Verifier({ mode: "rsa", key: `\n\n${publicKey}` }));
});

test("the headers and the time of what is signed here", () => {
  const callback = signedCallback({ clientSecret, accessToken: "tok", path: "/n", body: "{}" });
  assert.equal(callback.method, "POST");
  assert.equal(callback.headers["content-type"], "application/json");
  assert.equal(callback.headers["channel-id"], "95221");
  assert.equal(signTokenRequest({ clientId: "c", privateKey })["Content-Type"], "application/json");
  const result = hmac.verify(callback);
  assert.deepEqual(result.callback.unsigned, {
    externalId: callback.headers["x-external-id"],
    partnerId: "latih-test",
    channelId: "95221",
  });
  for (const time of [callback.headers["x-timestamp"], ack("52").headers["X-TIMESTAMP"]]) {
    assert.ok(Math.abs(Date.parse(time) - Date.now()) < 5000, time);
  }
});

test("every refusal has its status, code and message", () => {
  for (const [reason, status, caseCode, message] of [
    ["bad-request", 400, "00", "Bad request"],
    ["malformed-body", 400, "00", "Bad request"],
    ["malformed-request", 400, "00", "Bad request"],
    ["malformed-timestamp", 400, "01", "Invalid field format"],
    ["repeated-header", 400, "01", "Invalid field format"],
    ["missing-signature", 400, "02", "Invalid mandatory field"],
    ["missing-timestamp", 400, "02", "Invalid mandatory field"],
    ["bad-signature", 401, "00", "Unauthorized"],
    ["wrong-client-id", 401, "00", "Unauthorized"],
    ["stale-timestamp", 401, "00", "Unauthorized"],
    ["missing-token", 401, "01", "Invalid token"],
    ["invalid-token", 401, "01", "Invalid token"],
    ["not-found", 404, "01", "Transaction not found"],
    ["invalid-amount", 404, "13", "Invalid amount"],
    ["internal", 500, "00", "General error"],
    ["no-such-reason", 500, "00", "General error"],
  ]) {
    const reply = reject(reason, "52");
    const body = { responseCode: `${status}52${caseCode}`, responseMessage: message };
    assert.deepEqual([reply.status, JSON.parse(reply.body)], [status, body], reason);
    assert.equal(reply.headers["Content-Type"], "application/json");
  }
  const bill = JSON.parse(reject("not-found", "25").body);
  assert.equal(bill.responseMessage, "Invalid bill or virtual account");
});

test("a token cache with nothing in it, and a fetch that gives nothing", async () => {
  const answers = [undefined, null, { accessToken: "a", expiresIn: 900 }];
  const cache = new TokenCache(async () => answers.shift());
  cache.forget("a");
  await assert.rejects(cache.get(), { code: "bad-token-response" });
  await assert.rejects(cache.get(), { code: "bad-token-response" });
  assert.equal(await cache.get(), "a");
});

test("every error says what is wrong", () => {
  for (const code of [
    "bad-public-key",
    "bad-private-key",
    "key-too-short",
    "blank-secret",
    "secret-is-pem",
    "no-client-id",
    "no-access-token",
    "malformed-body",
    "malformed-request",
    "repeated-header",
    "bad-token-response",
    "bad-service-code",
  ]) {
    const error = new LatihError(code);
    assert.equal(error.name, "LatihError");
    assert.equal(error.code, code);
    assert.match(error.message, /\w+ \w+/, code);
  }
});
