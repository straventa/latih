// Shared by the tests: programs to start, a signing client of our own, and ports.

import { execFileSync, spawn } from "node:child_process";
import { createPrivateKey } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createHmac, sign } from "node:crypto";
import { stringToSign, timestamp } from "../mock/provider.mjs";

export const root = resolve(import.meta.dirname, "../..");
export const latih = resolve(process.env.LATIH ?? join(root, "target/debug/latih"));

export function folder(t) {
  const dir = mkdtempSync(join(tmpdir(), "latih-interop-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/** Starts a program and waits for a line that matches. It is stopped after `t`. */
export function start(t, command, args, ready, options = {}) {
  const child = spawn(command, args, { stdio: ["ignore", "pipe", "pipe"], ...options });
  t.after(() => child.kill());
  return new Promise((done, fail) => {
    let output = "";
    const read = (chunk) => {
      output += chunk;
      const found = ready.exec(output);
      if (found) done(found);
    };
    child.stdout.on("data", read);
    child.stderr.on("data", read);
    child.on("error", fail);
    child.on("exit", (code) => fail(new Error(`${command} ended (${code}): ${output}`)));
  });
}

/** `latih init` and `latih up` in `dir`, with callbacks to `app` if given. */
export async function latihUp(t, { dir, port, app, signing = "rsa", provider }) {
  execFileSync(latih, ["init"], { cwd: dir, stdio: "ignore" });
  const file = join(dir, "latih.toml");
  let settings = readFileSync(file, "utf8").replace(/^port = .*$/m, `port = ${port}`);
  settings = settings.replace(/^app_url = .*$/m, app ? `app_url = "${app}"` : "");
  writeFileSync(file, settings.replace(/^# signing = .*$/m, `signing = "${signing}"`));
  await start(t, latih, ["up", ...(provider ? ["--provider", provider] : [])], /listens on/, { cwd: dir });
  return `http://127.0.0.1:${port}`;
}

/** A server on 127.0.0.1 that records each request and answers with `reply`. */
export async function capture(t, port, reply) {
  const requests = [];
  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const received = {
      method: request.method, path: request.url, headers: request.headers,
      body: Buffer.concat(chunks).toString(),
    };
    requests.push(received);
    const [status, body] = reply(received);
    response.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(body));
  });
  await new Promise((done) => server.listen(port, "127.0.0.1", done));
  t.after(() => server.close());
  return requests;
}

export async function call(url, { method = "POST", headers, body }) {
  const response = await fetch(url, { method, headers, body, signal: AbortSignal.timeout(10000) });
  return { status: response.status, reply: await response.json().catch(() => null) };
}

let serial = 0;
export const unique = () => `${Date.now()}${String(++serial).padStart(5, "0")}`;

export function tokenRequest(keys, { time = timestamp(), body = { grantType: "client_credentials" }, key = keys.appPrivate, client = keys.clientId } = {}) {
  const signature = sign("sha256", Buffer.from(`${client}|${time}`), createPrivateKey(key));
  return {
    path: "/v1.0/access-token/b2b",
    headers: { "Content-Type": "application/json", "X-TIMESTAMP": time, "X-CLIENT-KEY": client, "X-SIGNATURE": signature.toString("base64") },
    body: JSON.stringify(body),
  };
}

/** A transaction request: symmetric with `token`, asymmetric without. */
export function transaction(keys, path, value, token, { secret = keys.clientSecret, method = "POST" } = {}) {
  const body = JSON.stringify(value);
  const time = timestamp();
  const text = stringToSign(method, path, body, time, token);
  const signature = token === undefined
    ? sign("sha256", Buffer.from(text), createPrivateKey(keys.appPrivate)).toString("base64")
    : createHmac("sha512", secret).update(text).digest("base64");
  return {
    method, path, body,
    headers: {
      "Content-Type": "application/json", "X-TIMESTAMP": time, "X-SIGNATURE": signature,
      "X-PARTNER-ID": keys.clientId, "X-EXTERNAL-ID": unique(), "CHANNEL-ID": "95221",
      ...(token !== undefined && { Authorization: `Bearer ${token}` }),
    },
  };
}

export async function getToken(base, keys) {
  const request = tokenRequest(keys);
  const { reply } = await call(base + request.path, request);
  return reply.accessToken;
}

const amount = { value: "10000.00", currency: "IDR" };

/** The request that creates each product. */
export const creates = {
  qris: () => ["/v1.0/qr/qr-mpm-generate", { partnerReferenceNo: unique(), amount, merchantId: "INTEROP" }],
  va: () => {
    const customerNo = unique();
    return ["/v1.0/transfer-va/create-va", {
      partnerServiceId: "   12345", customerNo, virtualAccountNo: `   12345${customerNo}`,
      virtualAccountName: "Interop Customer", trxId: unique(), totalAmount: amount,
    }];
  },
  ewallet: () => ["/v1.0/debit/payment-host-to-host", { partnerReferenceNo: unique(), amount, merchantId: "INTEROP" }],
  transfer: () => ["/v1.0/transfer-intrabank", {
    partnerReferenceNo: unique(), amount, sourceAccountNo: "1000000000",
    beneficiaryAccountNo: "2000000002", transactionDate: timestamp(),
  }],
  interbank: () => ["/v1.0/transfer-interbank", {
    partnerReferenceNo: unique(), amount, sourceAccountNo: "1000000000", beneficiaryAccountNo: "2000000002",
    beneficiaryAccountName: "Interop Customer", beneficiaryBankCode: "002", transactionDate: timestamp(),
  }],
};

/** `dir/keys` for the mock, made from the folder `latih init` wrote. */
export const latihKeys = (dir) => join(dir, ".latih");
