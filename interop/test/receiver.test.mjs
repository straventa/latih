// The example app of this repository against the mock provider: it must accept
// the mock's callbacks and refuse the broken ones. The app makes its orders at
// the mock, so its token call, create calls and status calls are tested too.

import assert from "node:assert/strict";
import { join } from "node:path";
import { test } from "node:test";
import { startMock } from "../mock/provider.mjs";
import { call, folder, root, start } from "./helpers.mjs";

// The success code of each callback, and the service code in refusals.
const products = { qris: "52", va: "25", ewallet: "56", transfer: "00" };
// What the app answers to each fault: [HTTP status, case code].
const faults = {
  forged: [401, "00"],
  body: [401, "00"],
  path: [401, "00"],
  oldkey: [401, "00"],
  noheader: [400, "02"],
  amount: [404, "13"],
};

for (const [index, signing] of ["rsa", "hmac"].entries()) {
  test(`example receiver, ${signing}`, async (t) => {
    const dir = folder(t);
    const port = 31240 + index;
    const app = `http://127.0.0.1:${port}`;
    const mock = await startMock({ dir, port: 31201 + index, app, signing });
    t.after(mock.close);
    await start(t, process.execPath, [join(root, "examples/node-receiver/server.mjs")], /listening on/, {
      env: { ...process.env, PORT: String(port), LATIH_DIR: dir, LATIH_URL: mock.url, LATIH_SIGNING: signing },
    });

    const post = (path, value) => call(app + path, { headers: {}, body: JSON.stringify(value) });
    const order = async (product) => (await post("/latih/create", { product })).reply;
    const credits = async ({ partnerReferenceNo }) => (await post("/latih/probe", { partnerReferenceNo })).reply.credits;
    const callback = async (value) => (await call(`${mock.url}/_mock/callback`, { headers: {}, body: JSON.stringify(value) })).reply;

    for (const [product, service] of Object.entries(products)) {
      await t.test(`${product}: paid, then the same and a new callback again`, async () => {
        const made = await order(product);
        const first = await callback({ reference: made.referenceNo });
        assert.equal(first.status, 200);
        assert.equal(first.reply.responseCode, `200${service}00`);
        assert.equal(await credits(made), 1);
        // The same request again, as a retry would send it.
        const repeat = await call(first.sent.url, first.sent);
        assert.equal(repeat.reply.responseCode, `200${service}00`);
        // A new X-EXTERNAL-ID and signature for the same payment.
        const again = await callback({ reference: made.referenceNo });
        assert.equal(again.reply.responseCode, `200${service}00`);
        assert.equal(await credits(made), 1);
      });

      for (const [fault, [status, caseCode]] of Object.entries(faults)) {
        await t.test(`${product}: ${fault} is refused`, async () => {
          const made = await order(product);
          const got = await callback({ reference: made.referenceNo, fault });
          assert.equal(got.status, status);
          assert.equal(got.reply.responseCode, `${status}${service}${caseCode}`);
          assert.equal(await credits(made), 0);
        });
      }

      // A virtual account notice is only sent for money received.
      if (product !== "va") {
        await t.test(`${product}: a failed payment is not credited`, async () => {
          const made = await order(product);
          const got = await callback({ reference: made.referenceNo, status: "06" });
          assert.equal(got.reply.responseCode, `200${service}00`);
          assert.equal(await credits(made), 0);
        });
      }

      await t.test(`${product}: a lost callback is found by asking the mock`, async () => {
        const made = await order(product);
        assert.equal((await post("/latih/reconcile", made)).status, 200);
        assert.equal(await credits(made), 0);
        await callback({ reference: made.referenceNo, send: false });
        assert.equal((await post("/latih/reconcile", made)).status, 200);
        assert.equal(await credits(made), 1);
      });
    }
  });
}
