// The same requests to `latih up` and to the mock provider must get the same
// status, response code and mandatory response fields, of the same types.
// Every difference is written down below with who the public document says is
// right. The test fails on a new difference and on one that has gone.

import assert from "node:assert/strict";
import { generateKeyPairSync } from "node:crypto";
import { test } from "node:test";
import { startMock, timestamp } from "../mock/provider.mjs";
import {
  call, creates, folder, latihKeys, latihUp, tokenRequest, transaction, unique,
} from "./helpers.mjs";

// The mandatory response fields of each service, from the ASPI pages that
// mock/provider.mjs cites.
const va = (...names) => names.map((name) => `virtualAccountData.${name}`);
const status = ["originalReferenceNo", "serviceCode", "latestTransactionStatus"];
const mandatory = {
  73: ["accessToken", "tokenType", "expiresIn"],
  47: ["referenceNo", "qrContent"],
  54: ["referenceNo"],
  27: va("partnerServiceId", "customerNo", "virtualAccountNo", "virtualAccountName", "trxId"),
  17: ["referenceNo", "beneficiaryAccountNo", "transactionDate"],
  18: ["referenceNo", "beneficiaryAccountNo"],
  51: status,
  55: status,
  36: [...status, "beneficiaryAccountNo", "sourceAccountNo", "referenceNumber"],
  26: va("partnerServiceId", "customerNo", "virtualAccountNo", "inquiryRequestId"),
};

const get = (value, path) => path.split(".").reduce((at, name) => at?.[name], value);
const kind = (value) => (Array.isArray(value) ? "array" : typeof value);

/** Fields both answers have, of different types. */
function typeDifferences(a, b, at = "") {
  return Object.keys(a ?? {}).filter((name) => b?.[name] !== undefined).flatMap((name) => {
    if (kind(a[name]) !== kind(b[name])) return [`${at}${name}: ${kind(a[name])} and ${kind(b[name])}`];
    return kind(a[name]) === "object" ? typeDifferences(a[name], b[name], `${at}${name}.`) : [];
  });
}

/** What of an answer is compared. */
function summary({ status: http, reply }, service) {
  const success = reply?.responseCode?.startsWith("20");
  const missing = success ? mandatory[service].filter((name) => get(reply, name) === undefined) : [];
  if (reply?.responseMessage === undefined && service !== 73) missing.push("responseMessage");
  return [http, reply?.responseCode, ...missing.map((name) => `no ${name}`)].join(" ");
}

/**
 * The differences found. `latih` and `mock` are what each answers; `verdict` says
 * what the document settles; A12 and so on are rows of docs/assumptions.md.
 */
const differences = {
  "token: old timestamp": {
    latih: "401 4017300", mock: "200 2007300",
    verdict: "document unclear (A4): ASPI states no age limit; Latih allows 300 seconds",
  },
  "qris: no partnerReferenceNo": {
    latih: "400 4004702", mock: "200 2004700",
    verdict: "Latih stricter than ASPI, on purpose (A27): the field is optional there",
  },
  "qris: no amount": {
    latih: "400 4004702", mock: "200 2004700",
    verdict: "Latih stricter than ASPI, on purpose (A27): the field is optional there",
  },
  "qris: X-EXTERNAL-ID not numeric": {
    latih: "200 2004700", mock: "400 4004701",
    verdict: "Latih more lenient than ASPI, on purpose (A12): ASPI says numeric string, some providers send UUIDs",
  },
  "va: status": {
    latih: "404 4042601", mock: "200 2002600",
    verdict: "document unclear: ASPI takes inquiryRequestId \"from Inquiry\" and does not say what an unknown one gets; Latih finds nothing, the mock ignores it",
  },
  "transfer: create": {
    latih: "202 2021700", mock: "200 2001700",
    verdict: "document unclear (A9): the ASPI sample shows 200, providers accept with 202",
  },
  "interbank: create": {
    latih: "202 2021800", mock: "200 2001800",
    verdict: "document unclear (A9): the ASPI sample shows 200, providers accept with 202",
  },
};

test("latih up and the mock answer the same requests alike", async (t) => {
  const dir = folder(t);
  const latih = await latihUp(t, { dir, port: 31220 });
  const mock = await startMock({ dir: latihKeys(dir), port: 31210 });
  t.after(mock.close);
  const keys = mock.keys;
  const sides = { latih, mock: mock.url };
  const found = {};

  /** Sends a request to both; `build` makes it for the side's token and references. */
  async function both(name, service, build) {
    const answers = {};
    for (const [side, base] of Object.entries(sides)) {
      const request = build(side);
      answers[side] = await call(base + request.path, request);
    }
    const [a, b] = [summary(answers.latih, service), summary(answers.mock, service)];
    if (a !== b) found[name] = { latih: a, mock: b };
    const types = typeDifferences(answers.latih.reply, answers.mock.reply);
    assert.deepEqual(types, [], `${name}: field types differ`);
    return answers;
  }

  const other = generateKeyPairSync("rsa", { modulusLength: 2048, privateKeyEncoding: { type: "pkcs8", format: "pem" }, publicKeyEncoding: { type: "spki", format: "pem" } });
  const without = (request, header) => {
    delete request.headers[header];
    return request;
  };

  // The access token call.
  const tokens = await both("token: right", 73, () => tokenRequest(keys));
  await both("token: another key", 73, () => tokenRequest(keys, { key: other.privateKey }));
  await both("token: unknown client", 73, () => tokenRequest(keys, { client: "nobody" }));
  await both("token: no X-SIGNATURE", 73, () => without(tokenRequest(keys), "X-SIGNATURE"));
  await both("token: no grantType", 73, () => tokenRequest(keys, { body: {} }));
  await both("token: wrong grantType", 73, () => tokenRequest(keys, { body: { grantType: "password" } }));
  await both("token: old timestamp", 73, () => tokenRequest(keys, { time: "2020-01-01T00:00:00+07:00" }));
  const token = (side) => tokens[side].reply.accessToken;

  const products = {
    qris: { service: 47, needs: "amount", query: [51, "/v1.0/qr/qr-mpm-query", "47"] },
    ewallet: { service: 54, needs: "partnerReferenceNo", query: [55, "/v1.0/debit/status", "54"] },
    va: { service: 27, needs: "virtualAccountName", query: [26, "/v1.0/transfer-va/status"] },
    transfer: { service: 17, needs: "sourceAccountNo", query: [36, "/v1.0/transfer/status", "17"] },
    interbank: { service: 18, needs: "beneficiaryBankCode", query: [36, "/v1.0/transfer/status", "18"] },
  };

  for (const [product, { service, needs, query }] of Object.entries(products)) {
    const [path, value] = creates[product]();
    const send = (body, headers) => (side) => {
      const request = transaction(keys, path, body, token(side));
      Object.assign(request.headers, headers);
      return request;
    };
    const made = await both(`${product}: create`, service, send(value));

    // The query by the provider's reference, by ours, and for nothing.
    const [code, queryPath, original] = query;
    const ask = (body) => (side) => transaction(keys, queryPath, body(side), token(side));
    if (product === "va") {
      const { partnerServiceId, customerNo, virtualAccountNo } = value;
      const number = { partnerServiceId, customerNo, virtualAccountNo };
      await both("va: status", code, ask(() => ({ ...number, inquiryRequestId: "interop-1" })));
      await both("va: status, no inquiryRequestId", code, ask(() => number));
      await both("va: status of an unknown number", code, ask(() => ({ ...number, virtualAccountNo: "   123450", customerNo: "0" })));
      await both("va: status, no customerNo", code, ask(() => ({ partnerServiceId, virtualAccountNo })));
    } else {
      await both(`${product}: query`, code, ask((side) => ({ originalReferenceNo: made[side].reply.referenceNo, serviceCode: original })));
      await both(`${product}: query by our reference`, code, ask(() => ({ originalPartnerReferenceNo: value.partnerReferenceNo, serviceCode: original })));
      await both(`${product}: query of an unknown payment`, code, ask(() => ({ originalReferenceNo: "nothing", serviceCode: original })));
      await both(`${product}: query, no serviceCode`, code, ask((side) => ({ originalReferenceNo: made[side].reply.referenceNo })));
    }

    // Refusals.
    await both(`${product}: create again`, service, send(value));
    const [, fresh] = creates[product]();
    await both(`${product}: no ${needs}`, service, send({ ...fresh, [needs]: undefined }));
    await both(`${product}: wrong secret`, service, (side) => transaction(keys, path, fresh, token(side), { secret: "not-the-secret" }));
    await both(`${product}: unknown token`, service, () => transaction(keys, path, fresh, "unknown"));
    await both(`${product}: no X-SIGNATURE`, service, (side) => without(send(fresh)(side), "X-SIGNATURE"));
    await both(`${product}: no X-EXTERNAL-ID`, service, (side) => without(send(fresh)(side), "X-EXTERNAL-ID"));
    await both(`${product}: CHANNEL-ID too long`, service, send(fresh, { "CHANNEL-ID": "123456" }));
  }

  // The rest is the same for every service: QRIS stands for them.
  const [path, value] = creates.qris();
  const qris = (body, headers = {}) => (side) => {
    const request = transaction(keys, path, body, token(side));
    Object.assign(request.headers, headers);
    return request;
  };
  await both("qris: signed with RSA, no token", 47, () => transaction(keys, path, value));
  const id = unique();
  await both("qris: an X-EXTERNAL-ID", 47, qris(creates.qris()[1], { "X-EXTERNAL-ID": id }));
  await both("qris: the X-EXTERNAL-ID again", 47, qris(creates.qris()[1], { "X-EXTERNAL-ID": id }));
  await both("qris: X-EXTERNAL-ID not numeric", 47, qris(creates.qris()[1], { "X-EXTERNAL-ID": `a-${timestamp().length}-b` }));
  await both("qris: no partnerReferenceNo", 47, qris({ ...creates.qris()[1], partnerReferenceNo: undefined }));
  await both("qris: no amount", 47, qris({ ...creates.qris()[1], amount: undefined }));
  await both("qris: amount without decimals", 47, qris({ ...creates.qris()[1], amount: { value: "10000", currency: "IDR" } }));
  await both("qris: the same reference, another amount", 47, qris({ ...value, amount: { value: "1.00", currency: "IDR" } }));

  if (process.env.SHOW) console.log(found);
  const expected = Object.fromEntries(Object.entries(differences).map(([name, d]) => [name, { latih: d.latih, mock: d.mock }]));
  assert.deepEqual(found, expected);
});
