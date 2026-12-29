// The providers' own SNAP SDKs against `latih up`. Each SDK runs in a container
// with no network; its requests cross to this process through files, and go on
// to `latih up` on 127.0.0.1. Needs docker, openssl and fetch.sh.

import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { promisify } from "node:util";
import { makeKeys } from "../mock/provider.mjs";
import {
  call, capture, creates, folder, getToken, latihKeys, latihUp, root, transaction,
} from "../test/helpers.mjs";

const images = {
  node: "node:24@sha256:9a870218441ce75f25e49dff2ab2a8eefd47004b77da810b4b51986adf4cffcc",
  php: "php:8.2-cli@sha256:c920cf7866c427c21c203fb0e7b1b7996554761bd1c34e5ea646054723df2abb",
};
const docker = (...args) => promisify(execFile)("docker", args, { timeout: 120000 });
const sdkDir = join(root, "interop/sdk");

// What each SDK got. Where this is not success, docs/interop.md says why.
const sdks = [
  {
    name: "midtrans-client (Node)", runtime: "node", provider: "midtrans", products: ["va", "qris", "ewallet"],
    expected: {
      token: "4007302",
      "va create": "2002700", "va status": "2002600", "qris create": "2004700", "qris status": "2005100",
      "ewallet create": "2005400", "ewallet status": "2005500",
      "va callback": true, "va callback, changed body": false, "qris callback": true, "qris callback, changed body": false,
      "ewallet callback": true, "ewallet callback, changed body": false,
    },
  },
  {
    name: "midtrans-php", runtime: "php", provider: "midtrans", driver: "midtrans", products: ["va", "qris", "ewallet"],
    expected: {
      token: "4007302", "va create": "2002700", "qris create": "2004700", "ewallet create": "2005400",
      "ewallet create with a URL": "4015400",
      "va callback": true, "va callback, changed body": false, "qris callback": true, "qris callback, changed body": false,
      "ewallet callback": true, "ewallet callback, changed body": false,
    },
  },
  {
    name: "doku-nodejs-library", runtime: "node", provider: "doku", products: ["va", "ewallet"], signing: "hmac",
    expected: {
      token: "2007300", "va create": "2002700", "ewallet create": "2005400",
      "processRequestBody keeps spaces in strings": false,
      "token request from Latih": true, "token request, changed time": false,
      "va callback": true, "va callback, changed body": false, "ewallet callback": true, "ewallet callback, changed body": false,
    },
  },
  {
    name: "nodejs-nicepay", runtime: "node", provider: "nicepay", products: ["va", "qris"],
    expected: {
      "token in UTC": "4017300", token: "2007300", "va create": "2002700", "qris create": "2004700",
      "va callback": true, "va callback, changed time": false, "qris callback": true, "qris callback, changed time": false,
    },
  },
  {
    name: "winpay/core (PHP)", runtime: "php", provider: "winpay", driver: "winpay", products: ["va", "qris"],
    expected: {
      "va create": "2002700", "qris create": "2004700",
      "va callback": true, "va callback, changed body": false, "qris callback": true, "qris callback, changed body": false,
    },
  },
];

/** The callbacks `latih up` sends for this provider, one for each product. */
async function callbacksFrom(latih, keys, received, products) {
  const callbacks = {};
  const token = await getToken(latih, keys);
  for (const product of products) {
    const request = transaction(keys, ...creates[product](), token);
    const made = (await call(latih + request.path, request)).reply;
    const reference = made.virtualAccountData?.virtualAccountNo ?? made.referenceNo;
    const view = (await call(`${latih}/_latih/view`, { method: "GET" })).reply;
    const payment = view.payments.find((p) => p.reference_no === reference || p.details.virtual_account_no === reference);
    const before = received.length;
    await call(`${latih}/_latih/command`, { headers: { "Content-Type": "application/json" }, body: JSON.stringify(payment.actions[0]) });
    const notice = () => received.slice(before).find((r) => !r.path.endsWith("/access-token/b2b"));
    for (let i = 0; i < 100 && !notice(); i += 1) await new Promise((done) => setTimeout(done, 50));
    callbacks[product] = notice();
  }
  return callbacks;
}

/** Sends on each request the container wrote, until stopped. */
function bridge(dir, latih, sent) {
  let stopped = false;
  const done = (async () => {
    const seen = new Set();
    while (!stopped) {
      for (const name of readdirSync(join(dir, "requests"), { withFileTypes: true }).filter((f) => f.isFile()).map((f) => f.name).filter((n) => n.endsWith(".json") && !seen.has(n)).sort()) {
        seen.add(name);
        const request = JSON.parse(readFileSync(join(dir, "requests", name), "utf8"));
        const body = Buffer.from(request.body, "base64");
        const headers = { ...request.headers };
        for (const name of ["host", "connection", "content-length", "accept-encoding", "expect", "transfer-encoding"]) delete headers[name];
        const response = await fetch(latih + request.path, { method: request.method, headers, body });
        const text = await response.text();
        sent.push({ ...request, body, reply: JSON.parse(text) });
        writeFileSync(join(dir, "responses", `${name}.tmp`), JSON.stringify({ status: response.status, text }));
        renameSync(join(dir, "responses", `${name}.tmp`), join(dir, "responses", name));
      }
      await new Promise((resume) => setTimeout(resume, 20));
    }
  })();
  return () => {
    stopped = true;
    return done;
  };
}

for (const [index, sdk] of sdks.entries()) {
  test(sdk.name, async (t) => {
    const work = folder(t);
    const dir = join(work, "bridge");
    for (const name of ["requests", "responses"]) mkdirSync(join(dir, name), { recursive: true });
    const signing = sdk.signing ?? "rsa";
    const app = `http://127.0.0.1:${31270 + index}`;
    const received = await capture(t, 31270 + index, () => [200, { responseCode: "2007300", accessToken: "interop-token" }]);
    // `latih up --provider` shapes the callbacks; its API does not change.
    const latih = await latihUp(t, { dir: work, port: 31225 + index, app, signing, provider: sdk.provider });
    const keys = makeKeys(latihKeys(work));
    const read = (name) => readFileSync(join(latihKeys(work), name), "utf8");
    const callbacks = await callbacksFrom(latih, keys, received, sdk.products);
    writeFileSync(join(dir, "input.json"), JSON.stringify({
      keys: { clientId: keys.clientId, clientSecret: keys.clientSecret, privateKey: keys.appPrivate, providerKey: read("provider_public.pem") },
      callbacks,
      tokenRequest: received.find((r) => r.path.endsWith("/access-token/b2b")),
    }));
    execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=merchants.sbx.midtrans.com",
      "-addext", "subjectAltName=DNS:merchants.sbx.midtrans.com",
      "-keyout", join(dir, "tls.key"), "-out", join(dir, "tls.crt")], { stdio: "ignore" });

    const sent = [];
    const stop = bridge(dir, latih, sent);
    t.after(stop);
    const name = `latih-interop-${process.pid}-${index}`;
    const user = ["--user", `${process.getuid()}:${process.getgid()}`];
    const mounts = ["-v", `${sdkDir}:/sdk:ro`, "-v", `${dir}:/bridge`,
      // Not writable: this process writes there, and would follow a link.
      "-v", `${join(dir, "responses")}:/bridge/responses:ro`];
    await docker("run", "-d", "--name", name, "--network", "none", "--add-host", "merchants.sbx.midtrans.com:127.0.0.1",
      ...user, ...mounts, images.node, "node", "/sdk/relay.mjs");
    t.after(() => docker("rm", "-f", name));
    for (let i = 0; i < 100 && !existsSync(join(dir, "ready")); i += 1) await new Promise((done) => setTimeout(done, 100));
    const command = sdk.runtime === "node" ? ["node", "/sdk/driver.mjs"] : ["php", "-d", "curl.cainfo=/bridge/tls.crt", "/sdk/driver.php"];
    await docker("run", "--rm", "--network", `container:${name}`, ...user, ...mounts, images[sdk.runtime], ...command, sdk.driver ?? sdk.provider);
    await stop();

    await t.test("what the SDK got from Latih, and Latih's callbacks in it", () => {
      assert.deepEqual(JSON.parse(readFileSync(join(dir, "result.json"), "utf8")), sdk.expected);
    });

    await t.test("Latih's Node library verifies what the SDK signed", async () => {
      const { Verifier, TokenVerifier } = await import(join(root, "node/dist/index.js"));
      const appKey = read("app_public.pem");
      for (const request of sent) {
        const accepted = request.reply.responseCode.startsWith("200");
        if (request.path === "/v1.0/access-token/b2b") {
          if (accepted) assert.equal(new TokenVerifier({ clientId: keys.clientId, key: appKey }).verifyTokenRequest(request).ok, true);
          continue;
        }
        const symmetric = request.headers.authorization !== undefined;
        const verifier = new Verifier({ mode: symmetric ? "hmac" : "rsa", key: symmetric ? keys.clientSecret : appKey });
        assert.equal(verifier.verify(request).ok, accepted, `${request.path}: ${request.reply.responseCode}`);
        assert.equal(verifier.verify({ ...request, body: Buffer.concat([request.body, Buffer.from("x")]) }).ok, false);
      }
      assert.ok(sent.length > 1);
    });
  });
}
