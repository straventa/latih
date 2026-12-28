// A small app that receives Latih's callbacks, using the Node standard library
// only. It is correct unless BREAK names one of the bugs in README.md.
// TEST CODE: the /latih routes make orders without a login.

import { createHash, createHmac, randomBytes, sign, timingSafeEqual, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";

const BREAKS = [
  "no-signature-check",
  "credit-twice",
  "dedupe-external-id",
  "ignore-amount",
  "credit-failed",
  "crash-bad-input",
  "rebuild-body",
];
const BREAK = process.env.BREAK ?? "";
if (BREAK && !BREAKS.includes(BREAK)) throw new Error(`BREAK must be one of: ${BREAKS.join(", ")}`);

const dir = process.env.LATIH_DIR ?? ".latih";
const file = (name) => readFileSync(join(dir, name), "utf8").trim();
const latih = process.env.LATIH_URL ?? "http://127.0.0.1:8520";
const hmac = process.env.LATIH_SIGNING === "hmac";
// The code the hosted sandbox asks for, to see that this app is yours.
const challenge = process.env.LATIH_CHALLENGE;
const clientId = file("client_id");
const clientSecret = file("client_secret");
const privateKey = file("app_private.pem");
const providerKey = file("provider_public.pem");

// A real app keeps these in its database.
const orders = new Map(); // by partner reference
const tokens = new Map(); // tokens given to the provider, and when each ends
const seenExternalIds = new Set();
let counter = 0;

const number = () => `${Date.now()}${String(++counter % 1000000).padStart(6, "0")}`;
// The time in Jakarta, as SNAP writes it.
const timestamp = () => `${new Date(Date.now() + 7 * 3600000).toISOString().slice(0, 19)}+07:00`;
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/** JSON without the white space between its parts. */
function minify(text) {
  return text.replace(/("(?:\\.|[^"\\])*")|\s+/g, (_, string) => string ?? "");
}

function sameText(a, b) {
  const [x, y] = [Buffer.from(a), Buffer.from(b)];
  return x.length === y.length && timingSafeEqual(x, y);
}

// Calls to the provider.

let providerToken = null;

async function post(path, body, headers) {
  const response = await fetch(latih + path, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...headers },
    body,
    signal: AbortSignal.timeout(5000),
    redirect: "error",
  });
  const reply = await response.json();
  if (!response.ok) {
    const error = new Error(`the provider answered ${reply.responseCode}`);
    error.code = reply.responseCode;
    throw error;
  }
  return reply;
}

/** A signed call. A token the provider no longer knows is replaced once. */
async function call(path, value) {
  try {
    return await signedCall(path, value);
  } catch (error) {
    // 401, any service, case 01: invalid token. `latih check` forgets tokens
    // each time it starts.
    if (!/^401..01$/.test(error.code)) throw error;
    providerToken = null;
    return signedCall(path, value);
  }
}

async function signedCall(path, value) {
  if (!providerToken || providerToken.ends < Date.now()) {
    const time = timestamp();
    const signature = sign("sha256", Buffer.from(`${clientId}|${time}`), privateKey);
    const reply = await post("/v1.0/access-token/b2b", '{"grantType":"client_credentials"}', {
      "X-TIMESTAMP": time,
      "X-CLIENT-KEY": clientId,
      "X-SIGNATURE": signature.toString("base64"),
    });
    providerToken = { value: reply.accessToken, ends: Date.now() + 600000 };
  }
  const body = JSON.stringify(value);
  const time = timestamp();
  const signed = `POST:${path}:${providerToken.value}:${sha256(body)}:${time}`;
  return post(path, body, {
    Authorization: `Bearer ${providerToken.value}`,
    "X-TIMESTAMP": time,
    "X-SIGNATURE": createHmac("sha512", clientSecret).update(signed).digest("base64"),
    "X-PARTNER-ID": clientId,
    "X-EXTERNAL-ID": number(),
    "CHANNEL-ID": "95221",
  });
}

// The test-only routes.

async function create({ product }) {
  const partner = `order-${number()}`;
  const amount = { value: "10000.00", currency: "IDR" };
  const merchantId = "EXAMPLE";
  let reference;
  if (product === "qris") {
    const body = { partnerReferenceNo: partner, amount, merchantId };
    reference = (await call("/v1.0/qr/qr-mpm-generate", body)).referenceNo;
  } else if (product === "va") {
    const reply = await call("/v1.0/transfer-va/create-va", {
      partnerServiceId: "   12345",
      virtualAccountName: "Example Customer",
      trxId: partner,
      totalAmount: amount,
      virtualAccountTrxType: "C",
    });
    reference = reply.virtualAccountData.virtualAccountNo;
  } else if (product === "ewallet") {
    const body = { partnerReferenceNo: partner, amount, merchantId };
    reference = (await call("/v1.0/debit/payment-host-to-host", body)).referenceNo;
  } else if (product === "transfer") {
    const reply = await call("/v1.0/transfer-intrabank", {
      partnerReferenceNo: partner,
      amount,
      sourceAccountNo: "1000000000",
      beneficiaryAccountNo: "2000000002",
      transactionDate: timestamp(),
    });
    reference = reply.referenceNo;
  } else {
    return [400, { error: "unknown product" }];
  }
  orders.set(partner, { product, partner, reference, amount: amount.value, credits: 0 });
  return [200, { partnerReferenceNo: partner, referenceNo: reference, amount: amount.value }];
}

/** Asks the provider whether an order was paid. */
async function paidAtProvider({ product, reference }) {
  if (product === "va") {
    const partnerServiceId = reference.slice(0, 8);
    const customerNo = reference.slice(8);
    const body = { partnerServiceId, customerNo, virtualAccountNo: reference };
    const reply = await call("/v1.0/transfer-va/status", body);
    return reply.virtualAccountData?.paymentFlagStatus === "00";
  }
  const [path, serviceCode] = {
    qris: ["/v1.0/qr/qr-mpm-query", "47"],
    ewallet: ["/v1.0/debit/status", "54"],
    transfer: ["/v1.0/transfer/status", "17"],
  }[product];
  const reply = await call(path, { originalReferenceNo: reference, serviceCode });
  return reply.latestTransactionStatus === "00";
}

async function reconcile({ partnerReferenceNo }) {
  const order = orders.get(partnerReferenceNo);
  if (!order) return [404, { error: "unknown order" }];
  if (order.credits === 0 && (await paidAtProvider(order))) credit(order);
  return [200, {}];
}

const probe = ({ partnerReferenceNo }) => {
  const order = orders.get(partnerReferenceNo);
  return order ? [200, { credits: order.credits }] : [404, { error: "unknown order" }];
};

// The callbacks.

function credit(order) {
  order.credits += 1;
}

function reply(service, status, code = "00", more = {}) {
  const responseCode = `${status}${service}${code}`;
  const responseMessage = status < 300 ? "Successful" : "Refused";
  return [status, { responseCode, responseMessage, ...more }];
}

/** The provider's request for a token, needed for HMAC callbacks only. */
function giveToken(request) {
  const { "x-client-key": client, "x-timestamp": time, "x-signature": signature } = request.headers;
  const fresh = Math.abs(Date.now() - Date.parse(time)) <= 300000;
  const signed = Buffer.from(`${client}|${time}`);
  const valid =
    client === clientId &&
    fresh &&
    Boolean(signature) &&
    verify("sha256", signed, providerKey, Buffer.from(signature, "base64"));
  if (!valid) return reply("73", 401);
  const token = randomBytes(24).toString("hex");
  tokens.set(token, Date.now() + 900000);
  return reply("73", 200, "00", { accessToken: token, tokenType: "Bearer", expiresIn: "900" });
}

/** The status and code that refuse a callback, or null if it is from the provider. */
function refusal(request, raw) {
  if (BREAK === "no-signature-check") return null;
  if (BREAK === "crash-bad-input") request.headers["x-signature"].trim();
  const signature = request.headers["x-signature"];
  const time = request.headers["x-timestamp"];
  if (!signature || !time) return [400, "02"];
  const token = request.headers.authorization?.replace(/^Bearer /i, "");
  if (hmac && !token) return [401, "01"];
  // The bytes as received, then the minified body.
  let bodies = [raw, minify(raw.toString("utf8"))];
  // The bug: a copy that was parsed and written again.
  if (BREAK === "rebuild-body") bodies = [JSON.stringify(JSON.parse(raw.toString("utf8")))];
  const valid = bodies.some((body) => {
    const parts = [request.method, request.url, ...(hmac ? [token] : []), sha256(body), time];
    const signed = parts.join(":");
    if (hmac) {
      return sameText(createHmac("sha512", clientSecret).update(signed).digest("base64"), signature);
    }
    return verify("sha256", Buffer.from(signed), providerKey, Buffer.from(signature, "base64"));
  });
  if (!valid) return [401, "00"];
  // The token is looked up after the signature.
  if (hmac && !(tokens.get(token) > Date.now())) return [401, "01"];
  return null;
}

/** Credits an order once, if the signed body says it was paid in full. */
function settle(request, service, { reference, partner, status, amount }, more = {}) {
  const order = [...orders.values()].find((o) => o.partner === partner && o.reference === reference);
  if (!order) return reply(service, 404, "01");
  if (status !== "00" && BREAK !== "credit-failed") return reply(service, 200, "00", more);
  const right = amount?.currency === "IDR" && amount.value === order.amount;
  if (!right && BREAK !== "ignore-amount") return reply(service, 404, "13");
  let repeated = order.credits > 0;
  if (BREAK === "credit-twice") repeated = false;
  if (BREAK === "dedupe-external-id") {
    const id = request.headers["x-external-id"];
    repeated = seenExternalIds.has(id);
    seenExternalIds.add(id);
  }
  if (!repeated) credit(order);
  return reply(service, 200, "00", more);
}

const notices = {
  "/v1.0/qr/qr-mpm-notify": ["52", (body) => notice(body, body.latestTransactionStatus)],
  "/v1.0/debit/notify": ["56", (body) => notice(body, body.latestTransactionStatus)],
  "/v1.0/transfer/notify": [
    "00",
    (body) => notice(body, body.additionalInfo?.latestTransactionStatus),
  ],
  "/v1.0/transfer-va/payment": [
    "25",
    (body) => ({
      reference: body.virtualAccountNo,
      partner: body.trxId,
      status: "00", // A payment notice is only sent for money received.
      amount: body.paidAmount,
    }),
  ],
};

function notice(body, status) {
  const { originalReferenceNo: reference, originalPartnerReferenceNo: partner, amount } = body;
  return { reference, partner, status, amount };
}

function callback(request, raw, [service, read]) {
  const refused = refusal(request, raw);
  if (refused) return reply(service, ...refused);
  let body;
  try {
    body = JSON.parse(raw.toString("utf8"));
  } catch {
    return reply(service, 400, "00");
  }
  let more = {};
  if (service === "25") {
    const { partnerServiceId, customerNo, virtualAccountNo, trxId, paymentRequestId } = body;
    more = {
      virtualAccountData: {
        partnerServiceId,
        customerNo,
        virtualAccountNo,
        virtualAccountName: "Example Customer",
        trxId,
        paymentRequestId,
        paymentFlagStatus: "00",
      },
    };
  }
  return settle(request, service, read(body), more);
}

// The server.

async function readBody(request) {
  const chunks = [];
  let size = 0;
  for await (const chunk of request) {
    size += chunk.length;
    if (size > 65536) throw new Error("the body is too large");
    chunks.push(chunk);
  }
  return Buffer.concat(chunks);
}

const testRoutes = { "/latih/create": create, "/latih/probe": probe, "/latih/reconcile": reconcile };

async function route(request) {
  const raw = await readBody(request);
  const path = request.url.split("?")[0];
  if (challenge && path === "/.well-known/latih-challenge") return [200, challenge];
  if (request.method !== "POST") return [404, {}];
  if (Object.hasOwn(testRoutes, path)) return testRoutes[path](JSON.parse(raw.toString("utf8")));
  if (path === "/v1.0/access-token/b2b") return giveToken(request);
  if (Object.hasOwn(notices, path)) return callback(request, raw, notices[path]);
  return [404, {}];
}

const server = createServer(async (request, response) => {
  let status = 500;
  let body = { error: "internal error" };
  try {
    [status, body] = await route(request);
  } catch (error) {
    // The message only: a request can hold a token.
    console.error(`${request.method} ${request.url.split("?")[0]}: ${error.message}`);
  }
  // Only the challenge code is plain text.
  const text = typeof body === "string";
  response.writeHead(status, { "Content-Type": text ? "text/plain" : "application/json" });
  response.end(text ? body : JSON.stringify(body));
});

server.listen(Number(process.env.PORT ?? 3000), "127.0.0.1", () => {
  console.log(`listening on 127.0.0.1:${server.address().port}${BREAK ? `, broken: ${BREAK}` : ""}`);
});
