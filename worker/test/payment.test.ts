import { evictDurableObject, runInDurableObject } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import { APP, bindings, Client, post, signedByProvider, stubOf, withApp } from "./helpers";

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  bindings.CALLBACKS_ENABLED = "true";
});

describe("a payment", () => {
  it("goes from QR to a signed callback and a paid status", async () => {
    const { app, client } = await withApp();
    const reference = await client.createQr();
    await client.pay(reference);
    const view = await client.settled();

    expect(view.callbacks[0]).toMatchObject({ outcome: "succeeded", status: 200 });
    expect(app.challenges()).toHaveLength(1);
    const [sent] = app.callbacks();
    expect(sent.url.href).toBe(`${APP}/snap/v1.0/qr/qr-mpm-notify`);
    expect(sent.init.redirect).toBe("manual");
    expect(await signedByProvider(sent, client.keys.provider_public_key)).toBe(true);
    expect(JSON.parse(String(sent.init.body))).toMatchObject({
      originalReferenceNo: reference,
      latestTransactionStatus: "00",
      amount: { value: "10000.00", currency: "IDR" },
    });
    const query = await client.call("/v1.0/qr/qr-mpm-query", { originalReferenceNo: reference, serviceCode: "47" });
    expect(await query.json()).toMatchObject({ latestTransactionStatus: "00" });
  });

  it("can be made by the demo app, with no app of the developer's", async () => {
    const client = await Client.start();
    const url = `${client.session.base_url}/_latih/demo`;
    for (let i = 0; i < 2; i++) {
      const response = await post(url, { type: "create_qris", amount: "5000.00" });
      expect(await response.json()).toMatchObject({ status: 200 });
    }
    expect((await client.view()).payments).toHaveLength(2);
  });
});

describe("two sessions", () => {
  it("share nothing", async () => {
    const first = await Client.start();
    const second = await Client.start();
    expect(first.session.id).not.toBe(second.session.id);
    for (const name of ["client_id", "client_secret", "private_key", "provider_public_key", "challenge_code"] as const) {
      expect(first.keys[name]).not.toBe(second.keys[name]);
    }
    const reference = await first.createQr();
    expect((await second.view()).payments).toEqual([]);
    const paid = await second.command({ type: "qris", action: "pay", reference_no: reference });
    expect(paid.status).toBe(400);
    // The keys of one session do not open the other.
    const crossed = await first.call("/v1.0/qr/qr-mpm-query", {}, {});
    const headers = { "X-SIGNATURE": "x", "X-TIMESTAMP": "2026-01-01T00:00:00Z" };
    const refused = await post(`${second.session.base_url}/v1.0/qr/qr-mpm-query`, {}, headers);
    expect(crossed.status).toBe(400);
    expect(refused.status).toBe(401);
  });
});

describe("saved state", () => {
  it("is all there after the object restarts, with the callbacks still waiting", async () => {
    const { app, client } = await withApp();
    app.answer = () => Response.json({ responseCode: "5005200" });
    const reference = await client.createQr();
    await client.pay(reference);
    await client.settled();

    await evictDurableObject(stubOf(client.session.id));
    const view = await client.view();
    expect(view.payments[0]).toMatchObject({ reference_no: reference, status: "00" });
    expect(view.waiting_callbacks).toBe(1);
    await runInDurableObject(stubOf(client.session.id), async (_, state) => {
      expect(await state.storage.getAlarm()).toBeGreaterThan(Date.now());
    });
    // The app's token and the references stay good.
    const query = await client.call("/v1.0/qr/qr-mpm-query", { originalReferenceNo: reference, serviceCode: "47" });
    expect(query.status).toBe(200);
  });
});

describe("requests at once", () => {
  it("lose no change", async () => {
    const client = await Client.start();
    await client.createQr();
    const references = await Promise.all(Array.from({ length: 10 }, () => client.createQr()));
    await Promise.all(references.map((r) => client.pay(r)));
    await evictDurableObject(stubOf(client.session.id));
    const view = await client.view();
    expect(view.payments).toHaveLength(11);
    expect(view.payments.filter((p) => p.status === "00")).toHaveLength(10);
  });

  it("lose no change while a callback waits for the app", async () => {
    const { app, client } = await withApp();
    let released = false;
    app.answer = async () => {
      // Waits inside the session's own context; a promise of the test's cannot.
      while (!released) await scheduler.wait(20);
      return Response.json({ responseCode: "2005200" });
    };
    const first = await client.createQr();
    await client.pay(first);
    await vi.waitFor(() => expect(app.callbacks()).toHaveLength(1));

    // No request waits for the delivery.
    const second = await client.createQr();
    await client.pay(second);
    released = true;
    const view = await client.settled(2);

    expect(view.callbacks.map((c) => c.outcome)).toEqual(["succeeded", "succeeded"]);
    await evictDurableObject(stubOf(client.session.id));
    expect((await client.view()).payments.map((p) => p.status)).toEqual(["00", "00"]);
  });
});
