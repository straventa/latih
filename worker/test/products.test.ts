// One payment of each other product, end to end.

import { SELF } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import { APP, Client, signedByProvider, timestamp, withApp } from "./helpers";

afterEach(() => vi.restoreAllMocks());

const AMOUNT = { value: "25000.00", currency: "IDR" };

/** The one callback, which the provider signed. */
async function callback(app: Awaited<ReturnType<typeof withApp>>["app"], client: Client, path: string) {
  const view = await client.settled();
  expect(view.callbacks[0]).toMatchObject({ outcome: "succeeded", status: 200 });
  const [sent] = app.callbacks();
  expect(sent.url.href).toBe(`${APP}${path}`);
  expect(await signedByProvider(sent, client.keys.provider_public_key)).toBe(true);
  expect(view.payments[0].status).toBe("00");
  return JSON.parse(String(sent.init.body)) as Record<string, unknown>;
}

describe("a virtual account payment", () => {
  it("goes from a new number to a signed callback", async () => {
    const { app, client } = await withApp();
    app.answer = () =>
      Response.json({ responseCode: "2002500", virtualAccountData: { paymentFlagStatus: "00" } });
    const made = await client.call("/v1.0/transfer-va/create-va", {
      partnerServiceId: "   12345",
      virtualAccountName: "Customer",
      trxId: "order-va",
      totalAmount: AMOUNT,
      virtualAccountTrxType: "C",
    });
    expect(made.status).toBe(200);
    const [{ reference_no }] = (await client.view()).payments;
    expect((await client.command({ type: "va", action: "pay", reference_no })).status).toBe(200);
    const body = await callback(app, client, "/snap/v1.0/transfer-va/payment");
    expect(body).toMatchObject({ trxId: "order-va", paidAmount: AMOUNT });
  });
});

describe("an e-wallet payment", () => {
  it("goes through the approval page to the app's own notify address", async () => {
    const { app, client } = await withApp();
    app.answer = () => Response.json({ responseCode: "2005600" });
    const made = await client.call("/v1.0/debit/payment-host-to-host", {
      partnerReferenceNo: "order-debit",
      amount: AMOUNT,
      merchantId: "shop",
      urlParams: [{ url: `${APP}/wallet/notify`, type: "PAY_NOTIFY", isDeeplink: "N" }],
    });
    expect(made.status).toBe(200);
    const { referenceNo, webRedirectUrl } = await made.json<{ referenceNo: string; webRedirectUrl: string }>();
    expect(webRedirectUrl).toBe(`${client.session.base_url}/pay/${referenceNo}`);
    expect((await SELF.fetch(webRedirectUrl)).status).toBe(200);
    const approved = await client.command({ type: "debit", action: "approve", reference_no: referenceNo });
    expect(approved.status).toBe(200);
    const body = await callback(app, client, "/wallet/notify");
    expect(body).toMatchObject({ originalReferenceNo: referenceNo, latestTransactionStatus: "00" });
  });

  it("refuses a notify address on a host that is not the target", async () => {
    const { client } = await withApp();
    const made = await client.call("/v1.0/debit/payment-host-to-host", {
      partnerReferenceNo: "order-elsewhere",
      amount: AMOUNT,
      urlParams: [{ url: "https://someone.else.example/", type: "PAY_NOTIFY", isDeeplink: "N" }],
    });
    expect(made.status).toBe(400);
  });
});

describe("a transfer", () => {
  it("is accepted, completed and notified with a signed callback", async () => {
    const { app, client } = await withApp();
    const made = await client.call("/v1.0/transfer-intrabank", {
      partnerReferenceNo: "order-transfer",
      amount: AMOUNT,
      sourceAccountNo: "1000000000",
      beneficiaryAccountNo: "2000000002",
      transactionDate: timestamp(),
    });
    expect(made.status).toBe(202);
    const { referenceNo } = await made.json<{ referenceNo: string }>();
    const done = await client.command({ type: "transfer", action: "complete", reference_no: referenceNo });
    expect(done.status).toBe(200);
    const body = await callback(app, client, "/snap/v1.0/transfer/notify");
    expect(body).toMatchObject({ originalReferenceNo: referenceNo });
  });
});
