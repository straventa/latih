// Runs one Node SDK in a container. Usage: node driver.mjs <sdk>
// Reads /bridge/input.json and writes what happened to /bridge/result.json.

import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const input = JSON.parse(readFileSync("/bridge/input.json", "utf8"));
const { keys, callbacks } = input;
const relay = "http://127.0.0.1:31280";
const amount = { value: "10000.00", currency: "IDR" };
let serial = 0;
const unique = () => `${Date.now()}${(serial += 1)}`;
const result = {};

/** A callback with one thing changed: the check must then fail. */
const changed = (c) => ({ ...c, body: c.body.replace("IDR", "USD"), timestamp: c.headers["x-timestamp"].replace(/^20/, "19") });

const bodies = {
  va: () => {
    const customerNo = unique();
    return {
      partnerServiceId: "   12345", customerNo, virtualAccountNo: `   12345${customerNo}`,
      virtualAccountName: "Interop Customer", trxId: unique(), totalAmount: amount,
    };
  },
  qris: () => ({ partnerReferenceNo: unique(), amount, merchantId: "INTEROP" }),
  ewallet: () => ({
    partnerReferenceNo: unique(), amount, merchantId: "INTEROP",
    urlParams: [{ url: "http://127.0.0.1/return", type: "PAY_RETURN", isDeeplink: "N" }],
  }),
};

const drivers = {
  async midtrans() {
    const { SnapBi, SnapBiConfig } = require("midtrans-client");
    Object.assign(SnapBiConfig, {
      SNAP_BI_SANDBOX_BASE_URL: relay, snapBiClientId: keys.clientId, snapBiPrivateKey: keys.privateKey,
      snapBiClientSecret: keys.clientSecret, snapBiPartnerId: keys.clientId, snapBiChannelId: "12345",
      snapBiPublicKey: keys.providerKey,
    });
    // Its own token call names the field grant_type; the documents say grantType.
    result.token = (await SnapBi.va().getAccessToken()).responseCode;
    // So the token is fetched here, signed by the SDK, and handed to it.
    const time = new Date().toISOString();
    // The relay is in this container, which has no network, so there is no TLS.
    // nosemgrep: typescript.react.security.react-insecure-request.react-insecure-request
    const token = await (await fetch(`${relay}/v1.0/access-token/b2b`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json", "X-TIMESTAMP": time, "X-CLIENT-KEY": keys.clientId,
        "X-SIGNATURE": SnapBi.getAsymmetricSignatureSha256WithRsa(keys.clientId, time, keys.privateKey),
      },
      body: '{"grantType":"client_credentials"}',
    })).json();
    for (const [name, make] of [["va", "va"], ["qris", "qris"], ["ewallet", "directDebit"]]) {
      const body = bodies[name]();
      const sdk = () => SnapBi[make]().withAccessToken(token.accessToken).withTimeStamp(new Date().toISOString());
      const made = await sdk().withBody(body).createPayment(unique());
      result[`${name} create`] = made.responseCode;
      const query = name === "va"
        ? { partnerServiceId: body.partnerServiceId, customerNo: body.customerNo, virtualAccountNo: body.virtualAccountNo }
        : { originalReferenceNo: made.referenceNo, serviceCode: name === "qris" ? "47" : "54" };
      result[`${name} status`] = (await sdk().withBody(query).getStatus(unique())).responseCode;
    }
    const verified = (c, timestamp) => SnapBi.notification()
      .withNotificationPayload(JSON.parse(c.body)).withSignature(c.headers["x-signature"])
      .withTimeStamp(timestamp ?? c.headers["x-timestamp"]).withNotificationUrlPath(c.path)
      .isWebhookNotificationVerified();
    for (const [product, c] of Object.entries(callbacks)) {
      result[`${product} callback`] = verified(c);
      result[`${product} callback, changed body`] = verified({ ...c, body: changed(c).body });
    }
  },

  async doku() {
    const config = require("doku-nodejs-library/_commons/config");
    const TokenService = require("doku-nodejs-library/_services/tokenService");
    const TokenController = require("doku-nodejs-library/_controllers/tokenController");
    const controller = new TokenController();
    // DOKU's own paths have prefixes Latih does not copy.
    Object.assign(config, { CORE_SANDBOX_BASE_URL: relay, ACCESS_TOKEN: "/v1.0/access-token/b2b" });
    const token = await controller.getTokenB2B(keys.privateKey, keys.clientId, false);
    result.token = token.responseCode;
    const send = async (path, body, sign = body) => {
      const timestamp = TokenService.generateTimestamp();
      const signature = TokenService.generateSymmetricSignature("POST", path, token.accessToken, sign, timestamp, keys.clientSecret);
      const response = await fetch(relay + path, {
        method: "POST",
        headers: {
          "Content-Type": "application/json", Authorization: `Bearer ${token.accessToken}`, "X-TIMESTAMP": timestamp,
          "X-SIGNATURE": signature, "X-PARTNER-ID": keys.clientId, "X-EXTERNAL-ID": unique(), "CHANNEL-ID": "95221",
        },
        body: JSON.stringify(body),
      });
      return (await response.json()).responseCode;
    };
    result["va create"] = await send("/v1.0/transfer-va/create-va", bodies.va());
    result["ewallet create"] = await send("/v1.0/debit/payment-host-to-host", bodies.ewallet());
    // Its other helper strips all white space, also inside strings.
    const body = bodies.va();
    result["processRequestBody keeps spaces in strings"] = TokenService.processRequestBody(body) === TokenService.minifyJSON(body);

    const request = (c) => ({ get: (name) => c.headers[name], body: JSON.parse(c.body), route: { path: c.path } });
    result["token request from Latih"] = controller.validateSignature(keys.clientId, request(input.tokenRequest), keys.providerKey);
    result["token request, changed time"] = controller.validateSignature(
      keys.clientId, request({ ...input.tokenRequest, headers: { ...input.tokenRequest.headers, "x-timestamp": changed(input.tokenRequest).timestamp } }), keys.providerKey,
    );
    for (const [product, c] of Object.entries(callbacks)) {
      const token_ = c.headers.authorization.replace(/^Bearer /, "");
      const verified = (value) => controller.validateSignatureSymmetric(request(value), token_, keys.clientSecret, c.path);
      result[`${product} callback`] = verified(c);
      result[`${product} callback, changed body`] = verified({ ...c, body: changed(c).body });
    }
  },

  async nicepay() {
    const { Snap } = require("nodejs-nicepay");
    const Config = require("nodejs-nicepay/lib/config");
    const Helper = require("nodejs-nicepay/lib/helper");
    Object.assign(Config, { SNAP_DEV_BASE_URL: relay });
    const snap = new Snap({ isProduction: false, privateKey: keys.privateKey, clientSecret: keys.clientSecret, clientId: keys.clientId });
    // A refusal is thrown as the HTTP response.
    const access = () => snap.requestSnapAccessToken({ grantType: "client_credentials", additionalInfo: {} })
      .catch((error) => error.data);
    // Its time is the computer's local time with +07:00 written after it.
    process.env.TZ = "UTC";
    result["token in UTC"] = (await access()).responseCode;
    process.env.TZ = "Asia/Jakarta";
    const token = await access();
    result.token = token.responseCode;
    for (const [name, path] of [["va", "/v1.0/transfer-va/create-va"], ["qris", "/v1.0/qr/qr-mpm-generate"]]) {
      const made = await snap.requestSnapTransaction(
        { body: bodies[name](), headers: { X_EXTERNAL_ID: unique(), CHANNEL_ID: "95221" } }, path, token.accessToken, "POST",
      );
      result[`${name} create`] = made.responseCode;
    }
    const helper = new Helper();
    // It takes the public key without its PEM lines.
    const bare = keys.providerKey.replace(/-----[^-]+-----|\s/g, "");
    for (const [product, c] of Object.entries(callbacks)) {
      const verified = (timestamp) => helper.verifySHA256RSA(`${c.headers["x-client-key"]}|${timestamp}`, bare, c.headers["x-signature"]);
      result[`${product} callback`] = verified(c.headers["x-timestamp"]);
      result[`${product} callback, changed time`] = verified(changed(c).timestamp);
    }
  },
};

await drivers[process.argv[2]]();
writeFileSync("/bridge/result.json", JSON.stringify(result));
