// A second, independent SNAP provider for testing, with the Node standard
// library only. It is written from public pages and shares no code and no test
// vectors with Latih, so that the two can be compared. Do not change it just to
// make it agree with Latih. TEST ONLY.
//
//   node provider.mjs --dir keys --port 41201 --app http://127.0.0.1:41202 [--signing hmac]
//
// ASPI pages, cited below by their short names:
//   [security] https://apidevportal.aspi-indonesia.or.id/api-services/keamanan
//   [mpm]      https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm
//   [va]       https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account
//   [debit]    https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit
//   [transfer] https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/trigger-transfer
//   [status]   https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/transaction-status-inquiry-bank
// Other pages:
//   [midtrans] https://docs.midtrans.com/reference/payment-notification-api
//   [durianpay] https://docs.durianpay.id/docs/snap-disbursement-api-implementation

import {
  createHash, createHmac, createPublicKey, generateKeyPairSync, randomBytes, sign,
  timingSafeEqual, verify,
} from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { isDeepStrictEqual, parseArgs } from "node:util";

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/** yyyy-MM-ddTHH:mm:ssTZD, here in Jakarta. [security] */
export const timestamp = () => `${new Date(Date.now() + 7 * 3600000).toISOString().slice(0, 19)}+07:00`;

/** [security] names "minify" and does not define it: white space between JSON parts is removed. */
export const minify = (text) => text.replace(/("(?:\\.|[^"\\])*")|\s+/g, (_, string) => string ?? "");

/**
 * [security]: symmetric is HMAC_SHA512 over METHOD:url:token:hash:time,
 * asymmetric is SHA256withRSA over METHOD:url:hash:time. The hash is the
 * lowercase hex SHA-256 of the minified body; the url is the relative one with
 * its query.
 */
export function stringToSign(method, path, body, time, token) {
  const parts = [method, path, ...(token === undefined ? [] : [token]), sha256(minify(body.toString())), time];
  return parts.join(":");
}

// [security] shows hex in its samples; https://docs.midtrans.com/reference/signature-generation
// and [durianpay] write and read Base64. Base64 is used here.
const hmac = (secret, text) => createHmac("sha512", secret).update(text).digest("base64");
const rsa = (key, text) => sign("sha256", Buffer.from(text), key).toString("base64");

export function hmacMatches(secret, text, signature) {
  const [a, b] = [Buffer.from(hmac(secret, text)), Buffer.from(signature)];
  return a.length === b.length && timingSafeEqual(a, b);
}

export const rsaMatches = (publicKey, text, signature) =>
  verify("sha256", Buffer.from(text), publicKey, Buffer.from(signature, "base64"));

/** Writes the keys a partner and the provider exchange, unless the folder has them. */
export function makeKeys(dir) {
  mkdirSync(dir, { recursive: true });
  const write = (name, text) => existsSync(join(dir, name)) || writeFileSync(join(dir, name), text);
  write("client_id", `mock-${randomBytes(6).toString("hex")}\n`);
  write("client_secret", `${randomBytes(32).toString("hex")}\n`);
  for (const owner of ["app", "provider"]) {
    if (existsSync(join(dir, `${owner}_private.pem`))) continue;
    const pair = generateKeyPairSync("rsa", {
      modulusLength: 2048,
      publicKeyEncoding: { type: "spki", format: "pem" },
      privateKeyEncoding: { type: "pkcs8", format: "pem" },
    });
    write(`${owner}_private.pem`, pair.privateKey);
    write(`${owner}_public.pem`, pair.publicKey);
  }
  const read = (name) => readFileSync(join(dir, name), "utf8").trim();
  return {
    clientId: read("client_id"),
    clientSecret: read("client_secret"),
    appPrivate: read("app_private.pem"),
    appPublic: createPublicKey(read("app_private.pem")),
    providerPrivate: read("provider_private.pem"),
  };
}

// The services. `need` lists the fields each page marks mandatory in the request.

const money = (value) => value && typeof value.value === "string" && typeof value.currency === "string";
const amountText = (value) => /^\d{1,16}\.\d{2}$/.test(value.value) && /^[A-Z]{3}$/.test(value.currency);

const services = {
  // [mpm] Generate QR, service 47: no request field is mandatory.
  "/v1.0/qr/qr-mpm-generate": { code: "47", method: "POST", need: [], make: "qris" },
  // [debit] service 54.
  "/v1.0/debit/payment-host-to-host": { code: "54", method: "POST", need: ["partnerReferenceNo"], make: "ewallet" },
  // [va] service 27.
  "/v1.0/transfer-va/create-va": { code: "27", method: "POST", need: ["virtualAccountName", "trxId"], make: "va" },
  // [transfer] services 17 and 18.
  "/v1.0/transfer-intrabank": {
    code: "17", method: "POST", make: "transfer",
    need: ["partnerReferenceNo", "amount", "beneficiaryAccountNo", "sourceAccountNo", "transactionDate"],
  },
  "/v1.0/transfer-interbank": {
    code: "18", method: "POST", make: "transfer",
    need: ["partnerReferenceNo", "amount", "beneficiaryAccountName", "beneficiaryAccountNo",
      "beneficiaryBankCode", "sourceAccountNo", "transactionDate"],
  },
  // [mpm] 51, [debit] 55, [status] 36: serviceCode is mandatory, the references optional.
  "/v1.0/qr/qr-mpm-query": { code: "51", method: "POST", need: ["serviceCode"], find: "qris" },
  "/v1.0/debit/status": { code: "55", method: "POST", need: ["serviceCode"], find: "ewallet" },
  "/v1.0/transfer/status": { code: "36", method: "POST", need: ["serviceCode"], find: "transfer" },
  // [va] Inquiry status, service 26.
  "/v1.0/transfer-va/status": {
    code: "26", method: "POST", find: "va", need: ["partnerServiceId", "customerNo", "virtualAccountNo"],
  },
};

/** responseCode is the HTTP status, the service code and the case code. [security] */
function answer(status, service, caseCode, message, more = {}) {
  return [status, { responseCode: `${status}${service}${caseCode}`, responseMessage: message, ...more }];
}

export function startMock({ dir, port = 0, app = null, signing = "rsa" }) {
  const keys = makeKeys(dir);
  const tokens = new Map(); // given to the partner: end of life
  const externalIds = new Set();
  const payments = new Map(); // by referenceNo, or the virtual account number
  const rotated = generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey;
  let count = 0;
  const number = () => `${Date.now()}${String(++count).padStart(6, "0")}`;

  // [security] Access token B2B, service 73.
  function giveToken(headers, body) {
    const time = headers["x-timestamp"];
    const client = headers["x-client-key"];
    const signature = headers["x-signature"];
    if (!time || !client || !signature) return answer(400, "73", "02", "Invalid Mandatory Field");
    // stringToSign = client_ID + "|" + X-TIMESTAMP. [security] states no age limit for it.
    if (client !== keys.clientId || !rsaMatches(keys.appPublic, `${client}|${time}`, signature)) {
      return answer(401, "73", "00", "Unauthorized. Signature");
    }
    if (body.grantType === undefined) return answer(400, "73", "02", "Invalid Mandatory Field grantType");
    if (body.grantType !== "client_credentials") return answer(400, "73", "01", "Invalid Field Format grantType");
    const accessToken = randomBytes(24).toString("base64url");
    tokens.set(accessToken, Date.now() + 900000);
    // [security]: expiresIn is a string, 900 seconds.
    return answer(200, "73", "00", "Successful", { accessToken, tokenType: "Bearer", expiresIn: "900" });
  }

  /** The reply that refuses a transaction request, or null. [security] */
  function refusal(method, path, headers, raw, code) {
    const time = headers["x-timestamp"];
    const signature = headers["x-signature"];
    for (const name of ["x-timestamp", "x-signature", "x-partner-id", "x-external-id", "channel-id"]) {
      if (!headers[name]) return answer(400, code, "02", `Invalid Mandatory Field ${name}`);
    }
    // X-PARTNER-ID String(36), X-EXTERNAL-ID numeric String(36), CHANNEL-ID String(5).
    for (const [name, form] of [["x-partner-id", /^.{1,36}$/], ["x-external-id", /^\d{1,36}$/], ["channel-id", /^.{1,5}$/]]) {
      if (!form.test(headers[name])) return answer(400, code, "01", `Invalid Field Format ${name}`);
    }
    // Authorization is conditional: with it the signature is symmetric, without it asymmetric.
    const authorization = headers.authorization;
    if (authorization === undefined) {
      if (!rsaMatches(keys.appPublic, stringToSign(method, path, raw, time), signature)) {
        return answer(401, code, "00", "Unauthorized. Signature");
      }
    } else {
      const token = authorization.replace(/^Bearer /, "");
      if (!(tokens.get(token) > Date.now())) return answer(401, code, "01", "Invalid Token (B2B)");
      if (!hmacMatches(keys.clientSecret, stringToSign(method, path, raw, time, token), signature)) {
        return answer(401, code, "00", "Unauthorized. Signature");
      }
    }
    // 409 00: "Cannot use same X-EXTERNAL-ID in same day". [security]
    const used = `${timestamp().slice(0, 10)} ${headers["x-external-id"]}`;
    if (externalIds.has(used)) return answer(409, code, "00", "Conflict");
    externalIds.add(used);
    return null;
  }

  /**
   * [security]: 404 18 is an "inconsistent request parameter found for the same
   * partner reference number", 409 01 the same one again.
   */
  function duplicate(code, body, same) {
    const before = [...payments.values()].find(same);
    if (!before) return null;
    return isDeepStrictEqual(before.request, body)
      ? answer(409, code, "01", "Duplicate partnerReferenceNo")
      : answer(404, code, "18", "Inconsistent Request");
  }

  function create(kind, code, body) {
    const ok = (more) => answer(200, code, "00", "Successful", more);
    if (kind === "va") {
      // [va]: partnerServiceId is 8 digits padded with spaces on the left, then customerNo.
      const partnerServiceId = (body.partnerServiceId ?? keys.clientId.slice(0, 8)).padStart(8, " ");
      const customerNo = body.customerNo ?? number();
      const virtualAccountNo = body.virtualAccountNo ?? partnerServiceId + customerNo;
      const repeated = duplicate(code, body, (p) => p.kind === "va" && p.trxId === body.trxId);
      if (repeated) return repeated;
      const data = {
        partnerServiceId, customerNo, virtualAccountNo,
        virtualAccountName: body.virtualAccountName, trxId: body.trxId,
        ...(body.totalAmount && { totalAmount: body.totalAmount }),
      };
      payments.set(virtualAccountNo, { kind, ...data, request: body, reference: virtualAccountNo, amount: body.totalAmount, status: "03" });
      return ok({ virtualAccountData: data });
    }
    const partnerReferenceNo = body.partnerReferenceNo;
    const repeated = partnerReferenceNo !== undefined
      && duplicate(code, body, (p) => p.kind === kind && p.partnerReferenceNo === partnerReferenceNo);
    if (repeated) return repeated;
    const reference = number();
    const payment = { kind, reference, partnerReferenceNo, amount: body.amount, status: "03", serviceCode: code, request: body };
    payments.set(reference, payment);
    const echo = partnerReferenceNo === undefined ? {} : { partnerReferenceNo };
    // [mpm]: referenceNo and qrContent are filled on success.
    if (kind === "qris") return ok({ referenceNo: reference, ...echo, qrContent: `MOCK-TEST-${reference}` });
    // [debit]: referenceNo is required on success.
    if (kind === "ewallet") return ok({ referenceNo: reference, ...echo, webRedirectUrl: `http://127.0.0.1/pay/${reference}` });
    // [transfer]: the mandatory response fields, which differ between 17 and 18.
    const more = code === "17"
      ? { beneficiaryAccountNo: body.beneficiaryAccountNo, transactionDate: body.transactionDate }
      : { beneficiaryAccountNo: body.beneficiaryAccountNo, beneficiaryBankCode: body.beneficiaryBankCode };
    // [transfer] samples answer 200 for an accepted transfer.
    return ok({ referenceNo: reference, ...echo, amount: body.amount, sourceAccountNo: body.sourceAccountNo, ...more });
  }

  function find(kind, code, body) {
    const ok = (more) => answer(200, code, "00", "Successful", more);
    const payment = [...payments.values()].find((p) => p.kind === kind && (kind === "va"
      ? p.reference === body.virtualAccountNo
      : p.reference === body.originalReferenceNo || (p.partnerReferenceNo !== undefined && p.partnerReferenceNo === body.originalPartnerReferenceNo)));
    // 404 01 Transaction Not Found. [security]
    if (!payment) return answer(404, code, "01", "Transaction Not Found");
    if (kind === "va") {
      // [va] status: inquiryRequestId is conditional and paymentRequestId required once paid.
      const paid = payment.status === "00";
      return ok({
        virtualAccountData: {
          partnerServiceId: payment.partnerServiceId, customerNo: payment.customerNo,
          virtualAccountNo: payment.reference, inquiryRequestId: body.inquiryRequestId ?? "",
          ...(paid && { paymentRequestId: payment.paymentRequestId, paidAmount: payment.paid }),
          paymentFlagStatus: paid ? "00" : "03",
        },
      });
    }
    // [mpm], [debit]: latestTransactionStatus 00 success, 03 pending, 06 failed.
    const common = {
      originalReferenceNo: payment.reference,
      ...(payment.partnerReferenceNo !== undefined && { originalPartnerReferenceNo: payment.partnerReferenceNo }),
      serviceCode: payment.serviceCode, latestTransactionStatus: payment.status,
      ...(payment.amount && { amount: payment.amount }),
    };
    if (kind !== "transfer") return ok(common);
    // [status]: these are also mandatory for a transfer.
    return ok({
      ...common,
      beneficiaryAccountNo: payment.request.beneficiaryAccountNo,
      sourceAccountNo: payment.request.sourceAccountNo,
      referenceNumber: payment.reference.slice(-30),
    });
  }

  /** The notification for a payment: its path and body. */
  function notification(payment, amount, status) {
    const reference = {
      originalReferenceNo: payment.reference,
      ...(payment.partnerReferenceNo !== undefined && { originalPartnerReferenceNo: payment.partnerReferenceNo }),
    };
    // [mpm] service 52: originalReferenceNo and latestTransactionStatus are mandatory.
    if (payment.kind === "qris") return ["/v1.0/qr/qr-mpm-notify", { ...reference, latestTransactionStatus: status, amount }];
    // [debit] service 56: the same two are mandatory.
    if (payment.kind === "ewallet") return ["/v1.0/debit/notify", { ...reference, latestTransactionStatus: status, amount }];
    // [va] service 25: partnerServiceId, customerNo, virtualAccountNo, paymentRequestId and paidAmount.
    if (payment.kind === "va") {
      return ["/v1.0/transfer-va/payment", {
        partnerServiceId: payment.partnerServiceId, customerNo: payment.customerNo,
        virtualAccountNo: payment.reference, trxId: payment.trxId,
        paymentRequestId: payment.paymentRequestId, paidAmount: amount,
      }];
    }
    // ASPI has no notification for services 17 and 18; this is [durianpay]'s sample.
    return ["/v1.0/transfer/notify", {
      ...reference, responseCode: "2000000", responseMessage: "Request has been processed successfully",
      amount, beneficiaryAccountNo: payment.request.beneficiaryAccountNo,
      // Only a transfer to another bank has a bank code.
      beneficiaryBankCode: payment.request.beneficiaryBankCode,
      sourceAccountNo: payment.request.sourceAccountNo,
      additionalInfo: { latestTransactionStatus: status, transactionStatusDesc: status === "00" ? "done" : "failed" },
    }];
  }

  /** In symmetric mode the provider first gets a token from the app, as service 73. [security] */
  async function appToken() {
    const time = timestamp();
    const response = await fetch(new URL("/v1.0/access-token/b2b", app), {
      method: "POST",
      headers: {
        "Content-Type": "application/json", "X-TIMESTAMP": time, "X-CLIENT-KEY": keys.clientId,
        "X-SIGNATURE": rsa(keys.providerPrivate, `${keys.clientId}|${time}`),
      },
      body: '{"grantType":"client_credentials"}',
      signal: AbortSignal.timeout(5000),
    });
    const reply = await response.json();
    if (!reply.accessToken) throw new Error(`the app gave no token: ${reply.responseCode}`);
    return reply.accessToken;
  }

  /**
   * Builds the signed callback for a payment. `fault` breaks it in one way:
   * forged, body, path, oldkey, noheader or amount (signed rightly, wrong sum).
   */
  async function callback({ reference, fault, status = "00" }) {
    const payment = payments.get(reference);
    if (!payment) throw new Error("unknown reference");
    payment.paymentRequestId ??= number();
    let amount = payment.amount ?? { value: "10000.00", currency: "IDR" };
    payment.status = status;
    payment.paid = amount;
    if (fault === "amount") amount = { ...amount, value: "1.00" };
    const [snapPath, value] = notification(payment, amount, status);
    const target = new URL(app.replace(/\/$/, "") + snapPath);
    const path = target.pathname + target.search;
    let body = JSON.stringify(value);
    const time = timestamp();
    const symmetric = signing === "hmac";
    const token = symmetric ? await appToken() : undefined;
    const signedPath = fault === "path" ? `${path}/other` : path;
    const text = stringToSign("POST", signedPath, body, time, token);
    let signature;
    if (symmetric) {
      const secret = fault === "forged" ? "not-the-secret" : fault === "oldkey" ? "the-previous-secret" : keys.clientSecret;
      signature = hmac(secret, text);
    } else if (fault === "forged") {
      // Right length, never made with a key.
      signature = randomBytes(256).toString("base64");
    } else {
      signature = rsa(fault === "oldkey" ? rotated : keys.providerPrivate, text);
    }
    if (fault === "body") body = body.replace(/"IDR"/, '"USD"');
    // [security]: the headers of a transaction request.
    const headers = {
      "Content-Type": "application/json", "X-TIMESTAMP": time, "X-SIGNATURE": signature,
      "X-PARTNER-ID": keys.clientId, "X-EXTERNAL-ID": number(), "CHANNEL-ID": "95221",
      ...(symmetric && { Authorization: `Bearer ${token}` }),
    };
    if (fault === "noheader") delete headers["X-SIGNATURE"];
    return { method: "POST", path, url: target.href, headers, body };
  }

  async function send(sent) {
    const response = await fetch(sent.url, {
      method: sent.method, headers: sent.headers, body: sent.body, signal: AbortSignal.timeout(5000),
    });
    return { status: response.status, reply: await response.json().catch(() => null) };
  }

  const server = createServer(async (request, response) => {
    let status = 500;
    let reply = { responseCode: "5000000", responseMessage: "General Error" };
    try {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const raw = Buffer.concat(chunks);
      const path = request.url.split("?")[0];
      const service = Object.hasOwn(services, path) ? services[path] : null;
      const code = path === "/v1.0/access-token/b2b" ? "73" : (service?.code ?? "00");
      let body;
      try {
        body = JSON.parse(raw.toString() || "{}");
      } catch {
        body = null;
      }
      if (body === null) {
        [status, reply] = answer(400, code, "00", "Bad Request");
      } else if (request.method === "POST" && path === "/_mock/callback") {
        // Test control: {reference, fault?, status?, send?: false}.
        const sent = await callback(body);
        status = 200;
        reply = { sent, ...(body.send !== false && (await send(sent))) };
      } else if (request.method === "POST" && path === "/v1.0/access-token/b2b") {
        [status, reply] = giveToken(request.headers, body);
      } else if (service && request.method === service.method) {
        const missing = service.need.find((field) => body[field] === undefined || body[field] === "");
        const refused = refusal(request.method, request.url, request.headers, raw, code);
        if (refused) [status, reply] = refused;
        else if (missing) [status, reply] = answer(400, code, "02", `Invalid Mandatory Field ${missing}`);
        else if (body.amount !== undefined && !(money(body.amount) && amountText(body.amount))) {
          // Money: value String(16,2), currency ISO 4217. [mpm]
          [status, reply] = answer(400, code, "01", "Invalid Field Format amount");
        } else [status, reply] = service.make ? create(service.make, code, body) : find(service.find, code, body);
      } else {
        [status, reply] = answer(404, "00", "00", "Not Found");
      }
    } catch (error) {
      console.error(error.message);
    }
    // [security]: a response carries Content-Type and X-TIMESTAMP.
    response.writeHead(status, { "Content-Type": "application/json", "X-TIMESTAMP": timestamp() });
    response.end(JSON.stringify(reply));
  });

  return new Promise((resolve) => {
    server.listen(port, "127.0.0.1", () => {
      resolve({ keys, url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() });
    });
  });
}

if (import.meta.main) {
  const { values } = parseArgs({
    options: {
      dir: { type: "string", default: "keys" }, port: { type: "string", default: "41201" },
      app: { type: "string" }, signing: { type: "string", default: "rsa" },
    },
  });
  const mock = await startMock({ ...values, port: Number(values.port) });
  console.log(`mock provider on ${mock.url}. TEST - NOT A PAYMENT`);
}
