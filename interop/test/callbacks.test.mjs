// The callbacks `latih up` sends and those the mock sends must have the same
// headers and mandatory fields, of the same types, and each must verify with
// the other side's verifier: Latih's with the mock's, the mock's with the Node
// library (build node/ first).

import assert from "node:assert/strict";
import { createPublicKey } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { hmacMatches, rsaMatches, startMock, stringToSign } from "../mock/provider.mjs";
import {
  call, capture, creates, folder, getToken, latihKeys, latihUp, root, transaction,
} from "./helpers.mjs";

// The mandatory fields of each notification: ASPI services 52, 56 and 25, and
// for a transfer the fields of Durianpay's sample, as ASPI has no notification.
const money = ["amount.value", "amount.currency"];
// A transfer inside one bank has no beneficiaryBankCode.
const transfer = [
  "originalReferenceNo", "originalPartnerReferenceNo", "responseCode", "responseMessage", ...money,
  "beneficiaryAccountNo", "sourceAccountNo", "additionalInfo.latestTransactionStatus",
];
const notices = {
  qris: ["/v1.0/qr/qr-mpm-notify", ["originalReferenceNo", "latestTransactionStatus"]],
  ewallet: ["/v1.0/debit/notify", ["originalReferenceNo", "latestTransactionStatus"]],
  va: ["/v1.0/transfer-va/payment", ["partnerServiceId", "customerNo", "virtualAccountNo", "paymentRequestId", "paidAmount.value", "paidAmount.currency"]],
  transfer: ["/v1.0/transfer/notify", transfer],
  interbank: ["/v1.0/transfer/notify", [...transfer, "beneficiaryBankCode"]],
};
const headers = ["content-type", "x-timestamp", "x-signature", "x-partner-id", "x-external-id", "channel-id"];

const get = (value, path) => path.split(".").reduce((at, name) => at?.[name], value);
const kind = (value) => (Array.isArray(value) ? "array" : typeof value);

function typeDifferences(a, b, at = "") {
  return Object.keys(a).filter((name) => b[name] !== undefined).flatMap((name) => {
    if (kind(a[name]) !== kind(b[name])) return [`${at}${name}: ${kind(a[name])} and ${kind(b[name])}`];
    return kind(a[name]) === "object" ? typeDifferences(a[name], b[name], `${at}${name}.`) : [];
  });
}

const reply = ({ path }) => (path.endsWith("/b2b")
  ? [200, { responseCode: "2007300", accessToken: "interop-token" }]
  : [200, { responseCode: "2002500" }]);

async function until(condition) {
  for (let i = 0; i < 100 && !condition(); i += 1) await new Promise((done) => setTimeout(done, 50));
  assert.ok(condition(), "no callback arrived");
}

for (const [index, signing] of ["rsa", "hmac"].entries()) {
  test(`callbacks of latih up and the mock, ${signing}`, async (t) => {
    const dir = folder(t);
    const [atLatih, atMock] = [41262 + index * 2, 41263 + index * 2];
    const fromLatih = await capture(t, atLatih, reply);
    const fromMock = await capture(t, atMock, reply);
    const latih = await latihUp(t, { dir, port: 41222 + index, app: `http://127.0.0.1:${atLatih}`, signing });
    const mock = await startMock({ dir: latihKeys(dir), port: 41212 + index, app: `http://127.0.0.1:${atMock}`, signing });
    t.after(mock.close);
    const keys = mock.keys;
    const file = (name) => readFileSync(join(latihKeys(dir), name), "utf8").trim();
    const providerKey = createPublicKey(file("provider_public.pem"));
    const { Verifier, TokenVerifier } = await import(join(root, "node/dist/index.js"));
    const library = new Verifier({ mode: signing, key: signing === "rsa" ? file("provider_public.pem") : keys.clientSecret });

    /** Whether the mock's verifier takes a callback `latih up` sent. */
    const mockAccepts = ({ method, path, headers: h, body }) => {
      const token = signing === "hmac" ? h.authorization.replace(/^Bearer /, "") : undefined;
      const text = stringToSign(method, path, body, h["x-timestamp"], token);
      return signing === "hmac"
        ? hmacMatches(keys.clientSecret, text, h["x-signature"])
        : rsaMatches(providerKey, text, h["x-signature"]);
    };

    for (const [product, [path, required]] of Object.entries(notices)) {
      await t.test(product, async () => {
        const sent = {};
        for (const [side, base, received] of [["latih", latih, fromLatih], ["mock", mock.url, fromMock]]) {
          const token = await getToken(base, keys);
          const request = transaction(keys, ...creates[product](), token);
          const made = (await call(base + request.path, request)).reply;
          const reference = made.virtualAccountData?.virtualAccountNo ?? made.referenceNo;
          if (side === "mock") {
            await call(`${base}/_mock/callback`, { headers: {}, body: JSON.stringify({ reference }) });
          } else {
            const view = (await call(`${base}/_latih/view`, { method: "GET" })).reply;
            // The first action of a new payment is the one that succeeds.
            const payment = view.payments.find((p) => p.reference_no === reference || p.details.virtual_account_no === reference);
            await call(`${base}/_latih/command`, { headers: { "Content-Type": "application/json" }, body: JSON.stringify(payment.actions[0]) });
          }
          await until(() => received.some((r) => r.path === path && r.body.includes(reference)));
          sent[side] = received.find((r) => r.path === path && r.body.includes(reference));
        }

        const bodies = Object.fromEntries(Object.entries(sent).map(([side, r]) => [side, JSON.parse(r.body)]));
        const lacking = [];
        for (const [side, request] of Object.entries(sent)) {
          for (const name of [...headers, ...(signing === "hmac" ? ["authorization"] : [])]) {
            if (request.headers[name] === undefined) lacking.push(`${side}: header ${name}`);
          }
          lacking.push(...required.filter((name) => get(bodies[side], name) === undefined).map((name) => `${side}: ${name}`));
        }
        assert.deepEqual(lacking, []);
        assert.deepEqual(typeDifferences(bodies.latih, bodies.mock), []);

        assert.ok(mockAccepts(sent.latih), "the mock refuses Latih's callback");
        assert.ok(!mockAccepts({ ...sent.latih, body: sent.latih.body.replace("IDR", "USD") }), "the mock takes a changed body");
        const check = (r) => library.verify({ method: r.method, path: r.path, headers: r.headers, body: Buffer.from(r.body) }).ok;
        assert.ok(check(sent.mock), "the library refuses the mock's callback");
        assert.ok(!check({ ...sent.mock, body: sent.mock.body.replace("IDR", "USD") }), "the library takes a changed body");
      });
    }

    if (signing === "hmac") {
      await t.test("the token request each side sends", () => {
        const tokens = new TokenVerifier({ clientId: keys.clientId, key: file("provider_public.pem") });
        for (const received of [fromLatih, fromMock]) {
          const request = received.find((r) => r.path === "/v1.0/access-token/b2b");
          assert.equal(tokens.verifyTokenRequest(request).ok, true);
          assert.deepEqual(JSON.parse(request.body), { grantType: "client_credentials" });
        }
        const { headers: h } = fromLatih.find((r) => r.path === "/v1.0/access-token/b2b");
        assert.ok(rsaMatches(providerKey, `${h["x-client-key"]}|${h["x-timestamp"]}`, h["x-signature"]));
      });
    }
  });
}
