// An app that receives QRIS and virtual account callbacks with latih-snap and the
// Node standard library, with the test routes `latih check` needs.
// TEST CODE: the /latih routes make orders without a login.

import { randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";

import {
  ack,
  reject,
  signTokenRequest,
  signTransaction,
  TokenCache,
  TokenVerifier,
  Verifier,
} from "latih-snap";

const dir = process.env.LATIH_DIR ?? ".latih";
const file = (name) => readFileSync(join(dir, name), "utf8").trim();
const latih = process.env.LATIH_URL ?? "http://127.0.0.1:8520";
const mode = process.env.LATIH_SIGNING === "hmac" ? "hmac" : "rsa";
const clientId = file("client_id");
const clientSecret = file("client_secret");
const privateKey = file("app_private.pem");
const providerKey = file("provider_public.pem");

const verifier = new Verifier({ mode, key: mode === "hmac" ? clientSecret : providerKey });
const tokenVerifier = new TokenVerifier({ clientId, key: providerKey });

// A real app keeps these in its database.
const orders = new Map(); // by partner reference
const issued = new Map(); // tokens given to the provider, and when each ends
let counter = 0;
const number = () => `${Date.now()}${String(++counter % 1000000).padStart(6, "0")}`;

// Calls to the provider.

async function post(path, body, headers) {
  const response = await fetch(latih + path, {
    method: "POST",
    headers,
    body,
    signal: AbortSignal.timeout(5000),
    redirect: "error",
  });
  return response.json();
}

const tokens = new TokenCache(() => {
  const headers = signTokenRequest({ clientId, privateKey });
  return post("/v1.0/access-token/b2b", '{"grantType":"client_credentials"}', headers);
});

/** A signed call. A token the provider no longer knows is replaced once. */
async function call(path, value, again = true) {
  const accessToken = await tokens.get();
  const body = JSON.stringify(value);
  const headers = signTransaction({ method: "POST", path, body, clientSecret, accessToken });
  const reply = await post(path, body, {
    ...headers,
    "X-PARTNER-ID": clientId,
    "X-EXTERNAL-ID": number(),
    "CHANNEL-ID": "95221",
  });
  // 401, any service, case 01: invalid token.
  if (again && /^401..01$/.test(reply.responseCode)) {
    tokens.forget(accessToken);
    return call(path, value, false);
  }
  if (!String(reply.responseCode).startsWith("2")) {
    throw new Error(`the provider answered ${reply.responseCode}`);
  }
  return reply;
}

// The test-only routes.

async function create({ product }) {
  const partner = `order-${number()}`;
  const amount = { value: "10000.00", currency: "IDR" };
  let reference;
  if (product === "qris") {
    const request = { partnerReferenceNo: partner, amount, merchantId: "EXAMPLE" };
    reference = (await call("/v1.0/qr/qr-mpm-generate", request)).referenceNo;
  } else if (product === "va") {
    const reply = await call("/v1.0/transfer-va/create-va", {
      partnerServiceId: "   12345",
      virtualAccountName: "Example Customer",
      trxId: partner,
      totalAmount: amount,
      virtualAccountTrxType: "C",
    });
    reference = reply.virtualAccountData.virtualAccountNo;
  } else {
    return [400, { error: "this example has qris and va" }];
  }
  orders.set(partner, { product, partner, reference, amount: amount.value, credits: 0 });
  return [200, { partnerReferenceNo: partner, referenceNo: reference, amount: amount.value }];
}

/** Asks the provider whether an order was paid. */
async function paidAtProvider({ product, reference }) {
  if (product === "va") {
    const reply = await call("/v1.0/transfer-va/status", {
      partnerServiceId: reference.slice(0, 8),
      customerNo: reference.slice(8),
      virtualAccountNo: reference,
    });
    return reply.virtualAccountData?.paymentFlagStatus === "00";
  }
  const request = { originalReferenceNo: reference, serviceCode: "47" };
  return (await call("/v1.0/qr/qr-mpm-query", request)).latestTransactionStatus === "00";
}

async function reconcile({ partnerReferenceNo }) {
  const order = orders.get(partnerReferenceNo);
  if (!order) return [404, { error: "unknown order" }];
  // Checked again after the query: the callback may have come meanwhile.
  if (order.credits === 0 && (await paidAtProvider(order)) && order.credits === 0) {
    order.credits += 1;
  }
  return [200, {}];
}

function probe({ partnerReferenceNo }) {
  const order = orders.get(partnerReferenceNo);
  return order ? [200, { credits: order.credits }] : [404, { error: "unknown order" }];
}

// The callbacks.

/** The provider's request for a token, needed for HMAC callbacks only. */
function giveToken(request) {
  const result = tokenVerifier.verifyTokenRequest({ headers: request.headers });
  if (!result.ok) return reject(result.reason, "73");
  const accessToken = randomBytes(24).toString("hex");
  issued.set(accessToken, Date.now() + 900000);
  return ack("73", { accessToken, tokenType: "Bearer", expiresIn: "900" });
}

/**
 * Credits an order once, if it was paid in full. A database does this in one
 * transaction, with a unique key on the provider and its reference.
 */
function settle(service, { reference, partner, status, amount }, fields) {
  const order = orders.get(partner);
  if (!order || order.reference !== reference) return reject("not-found", service);
  if (status !== "00") return ack(service, fields);
  if (amount?.currency !== "IDR" || amount.value !== order.amount) {
    return reject("invalid-amount", service);
  }
  if (order.credits === 0) order.credits += 1;
  return ack(service, fields);
}

const notices = {
  "/v1.0/qr/qr-mpm-notify": {
    service: "52",
    apply: (body) =>
      settle("52", {
        reference: body.originalReferenceNo,
        partner: body.originalPartnerReferenceNo,
        status: body.latestTransactionStatus,
        amount: body.amount,
      }),
  },
  "/v1.0/transfer-va/payment": {
    service: "25",
    apply: (body) => {
      const { partnerServiceId, customerNo, virtualAccountNo, trxId, paymentRequestId } = body;
      const virtualAccountData = {
        partnerServiceId,
        customerNo,
        virtualAccountNo,
        virtualAccountName: "Example Customer",
        trxId,
        paymentRequestId,
        paymentFlagStatus: "00",
      };
      // A payment notice is only sent for money received.
      const paid = { reference: virtualAccountNo, partner: trxId, status: "00" };
      return settle("25", { ...paid, amount: body.paidAmount }, { virtualAccountData });
    },
  },
};

function callback(request, body, { service, apply }) {
  const result = verifier.verify({
    method: request.method,
    path: request.url,
    headers: request.headers,
    body,
  });
  if (!result.ok) return reject(result.reason, service);
  // HMAC: the token is looked up after the signature.
  if (mode === "hmac" && !(issued.get(result.callback.accessToken) > Date.now())) {
    return reject("invalid-token", service);
  }
  try {
    return apply(JSON.parse(result.callback.body.toString("utf8")));
  } catch {
    return reject("bad-request", service);
  }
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

/** A SNAP reply, or a status and a value for the test routes. */
async function route(request) {
  const body = await readBody(request);
  const path = request.url.split("?")[0];
  if (request.method === "POST") {
    if (path === "/v1.0/access-token/b2b") return giveToken(request);
    if (Object.hasOwn(notices, path)) return callback(request, body, notices[path]);
    if (Object.hasOwn(testRoutes, path)) {
      const [status, value] = await testRoutes[path](JSON.parse(body.toString("utf8")));
      return { status, headers: { "Content-Type": "application/json" }, body: JSON.stringify(value) };
    }
  }
  return { status: 404, headers: {}, body: "" };
}

const server = createServer(async (request, response) => {
  try {
    const { status, headers, body } = await route(request);
    response.writeHead(status, headers).end(body);
  } catch (error) {
    // The message only: a request can hold a token.
    console.error(`${request.method} ${request.url.split("?")[0]}: ${error.message}`);
    response.writeHead(500).end();
  }
});

server.listen(Number(process.env.PORT ?? 3000), "127.0.0.1", () => {
  console.log(`listening on 127.0.0.1:${server.address().port}`);
});
